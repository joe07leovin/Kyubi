use crate::{Central, Refused, Settings};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Which way an edge schema is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// How data arrives: mapped into the central schema.
    In,
    /// How data leaves: mapped out of the central schema.
    #[default]
    Out,
}

impl Direction {
    /// Whether this is [`Direction::Out`] (a contract's default, left out of its file).
    #[must_use]
    pub fn is_out(&self) -> bool {
        *self == Self::Out
    }
}

/// One field of an edge schema: its name on the edge side, its central type, and the central
/// part it is proposed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeField {
    /// The field's name on the edge side (`reading.value`, `Equipment.Code`, `payload.time`).
    pub name: String,
    /// Its central type.
    #[serde(rename = "type")]
    pub kind: String,
    /// The central part a mapping proposes for it; none leaves it for a person to fill.
    #[serde(default)]
    pub from: Option<String>,
    /// A field the output can't do without: an unmapped required field is "can't take it".
    #[serde(default)]
    pub required: bool,
    /// The one way this field is used (a level of a source's address is `in` only); none for
    /// both. An outbound proposal and fit leave `in`-only fields out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

impl EdgeField {
    /// Whether the field is used in `direction`.
    #[must_use]
    pub fn faces(&self, direction: Direction) -> bool {
        self.direction.is_none_or(|d| d == direction)
    }
}

/// How a source's addresses (its tag names) read as levels, for an edge schema used inbound:
/// split at a separator into levels named from the left (`head`), from the right (`tail`) and
/// numbered between, or cut at signs that start each level (`marks`, IEC 81346 style). A
/// source's own shape, once confirmed, names every level in order (`levels`): a name with
/// another number of levels does not fit its contract. Names only, read from the pack.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// The separator between levels; empty with `marks`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub split: String,
    /// Names of the leading levels, from the left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub head: Vec<String>,
    /// Names of the trailing levels, from the right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tail: Vec<String>,
    /// The name levels between head and tail take, numbered from 1 (`folder1`); none numbers
    /// them by position alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub between: Option<String>,
    /// A source's own shape: every level, in order (set by a confirmed proposal).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<String>,
    /// A sign that starts a level, and the level it starts (instead of `split`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<String, String>,
    /// Levels that must hold one value (a namespace).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fixed: BTreeMap<String, String>,
    /// The field that holds the whole name: what a name with no shape (a messy name, a name
    /// from a document) is mapped by.
    pub whole: String,
}

/// An edge schema: a two-way profile to the central schema, pack data, versioned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeSchema {
    /// Its id (`postgres-context`, `sparkplug-paths`).
    pub id: String,
    /// Its version; a change to its fields is a new version.
    pub version: u32,
    /// Its name as people say it.
    pub title: String,
    /// Which ways it is used.
    pub directions: BTreeSet<Direction>,
    /// The shape (`tables`, `topic`, `path`, `series`, `cards`); names only, read from the pack.
    pub style: String,
    /// A topic or path template; every `{name}` is a central part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Native type names of the target and the central type each reads as (information_schema
    /// `data_type`, a REST catalog's attribute types).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub native: BTreeMap<String, String>,
    /// How a REST catalog describes itself (paths and keys), for targets that can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discover: Option<Discover>,
    /// How a source's addresses read as levels, for a schema used inbound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<Address>,
    /// Its fields.
    #[serde(default)]
    pub field: Vec<EdgeField>,
}

/// How to read a REST catalog's own description of itself: the paths the output asks, and
/// the keys of its answers. Data in the edge schema; no vendor in code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discover {
    /// The path of the class list.
    pub classes: String,
    /// The path of one class's attributes; `{class}` is the class id.
    pub attributes: String,
    /// The path of the relations list.
    pub relations: String,
    /// The key holding each answer's list.
    pub list: String,
    /// The key of an item's id.
    pub id_key: String,
    /// The key of an attribute's name.
    pub name_key: String,
    /// The key of an attribute's type.
    pub type_key: String,
    /// The native type a class itself reads as.
    pub class_type: String,
    /// What a relation's field name starts with.
    pub relation_prefix: String,
    /// The native type a relation reads as.
    pub relation_type: String,
}

impl EdgeSchema {
    /// An edge schema from its pack text, checked against the central schema.
    ///
    /// # Errors
    /// Too large, not an edge schema, an unknown part or type, a field twice, or a template
    /// naming something that is not a central part.
    pub fn parse(text: &str, central: &Central, settings: &Settings) -> Result<Self, Refused> {
        if text.len() > settings.max_bytes {
            return Err(Refused::new("edge schema: larger than max_bytes"));
        }
        let schema: Self = kyubi_strict::load(
            text,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| Refused::new(format!("edge schema: {e}")))?;
        schema.check(central, settings)?;
        Ok(schema)
    }

    pub(crate) fn check(&self, central: &Central, settings: &Settings) -> Result<(), Refused> {
        let id = &self.id;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Refused::new(
                "edge schema: its id must be letters, digits and -",
            ));
        }
        if self.directions.is_empty() {
            return Err(Refused::new(format!("edge schema {id}: no direction")));
        }
        if self.field.len() > settings.max_fields {
            return Err(Refused::new(format!(
                "edge schema {id}: more than max_fields"
            )));
        }
        let mut names = BTreeSet::new();
        for f in &self.field {
            if !names.insert(f.name.as_str()) {
                return Err(Refused::new(format!("edge schema {id}: {} twice", f.name)));
            }
            if !central.has_type(&f.kind) {
                return Err(Refused::new(format!(
                    "edge schema {id}: {} has an unknown type {}",
                    f.name, f.kind
                )));
            }
            if let Some(from) = &f.from {
                let part = central.part(from).ok_or_else(|| {
                    Refused::new(format!(
                        "edge schema {id}: {} is from an unknown part {from}",
                        f.name
                    ))
                })?;
                if !Central::fits(&part.kind, &f.kind) {
                    return Err(Refused::new(format!(
                        "edge schema {id}: {} is {} but {from} is {}",
                        f.name, f.kind, part.kind
                    )));
                }
            }
        }
        for kind in self.native.values() {
            if !central.has_type(kind) {
                return Err(Refused::new(format!(
                    "edge schema {id}: native type reads as unknown {kind}"
                )));
            }
        }
        if let Some(address) = &self.address {
            crate::source::check_address(self, address, settings)?;
        }
        if let Some(template) = &self.template {
            for name in placeholders(template)? {
                if central.part(name).is_none() {
                    return Err(Refused::new(format!(
                        "edge schema {id}: its template names {{{name}}}, not a central part"
                    )));
                }
            }
        }
        Ok(())
    }

    /// One field by name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&EdgeField> {
        self.field.iter().find(|f| f.name == name)
    }

    /// `id@version`, the name a contract cites.
    #[must_use]
    pub fn cite(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }
}

/// The `{name}`s of a template.
pub(crate) fn placeholders(template: &str) -> Result<Vec<&str>, Refused> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .ok_or_else(|| Refused::new("a template has a { without }"))?;
        out.push(&after[..close]);
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return Err(Refused::new("a template has a } without {"));
    }
    Ok(out)
}

/// The one edge-schema library: every pack in a folder, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    schemas: BTreeMap<String, EdgeSchema>,
}

impl Library {
    /// Every `*.toml` in `folder`, each checked; a bad pack is refused with its file name.
    ///
    /// # Errors
    /// The folder can't be read, a pack is refused, or two packs share an id.
    pub fn load(folder: &Path, central: &Central, settings: &Settings) -> Result<Self, Refused> {
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .map_err(|e| Refused::new(format!("edge schemas: {}: {e}", folder.display())))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        files.sort();
        let mut library = Self::default();
        for path in files {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| Refused::new(format!("{}: {e}", path.display())))?;
            let schema = EdgeSchema::parse(&text, central, settings)
                .map_err(|e| Refused::new(format!("{}: {e}", path.display())))?;
            library.add(schema)?;
        }
        Ok(library)
    }

    /// Add one edge schema (an upload, a confirmed tag pattern, a discovered target).
    ///
    /// # Errors
    /// Its id is taken.
    pub fn add(&mut self, schema: EdgeSchema) -> Result<(), Refused> {
        if self.schemas.contains_key(&schema.id) {
            return Err(Refused::new(format!("edge schemas: {} twice", schema.id)));
        }
        self.schemas.insert(schema.id.clone(), schema);
        Ok(())
    }

    /// One edge schema by id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&EdgeSchema> {
        self.schemas.get(id)
    }

    /// Every edge schema used in `direction`, by id.
    pub fn facing(&self, direction: Direction) -> impl Iterator<Item = &EdgeSchema> {
        self.schemas
            .values()
            .filter(move |s| s.directions.contains(&direction))
    }
}
