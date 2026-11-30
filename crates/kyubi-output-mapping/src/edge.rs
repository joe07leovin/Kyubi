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
    /// The target object it belongs to ([`EdgeObject::name`]); absent means the part of its
    /// name before the first `.`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// Why the part it is proposed from is a guess a person should confirm (matched by
    /// meaning, not by name); absent when it is not one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guess: Option<String>,
    /// For a target Kyubi makes itself: the field is written to the column the output's own
    /// layout gives its part (the layout is the one drawing of the table,
    /// docs/designs/output-tables.md), never to a column named after the field. False: the
    /// column is named after the field (a field a person names).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub layout_column: bool,
    /// The central type the target's own description reads as, when it differs from `type`
    /// because of how the target holds it: a time written as whole milliseconds describes as
    /// `integer`; a coded part written as its label describes as `text`. Absent: `type`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub described: Option<String>,
}

impl EdgeField {
    #[must_use]
    pub fn faces(&self, direction: Direction) -> bool {
        self.direction.is_none_or(|d| d == direction)
    }
    /// The central type the target describes this field as ([`EdgeField::described`]).
    #[must_use]
    pub fn described(&self) -> &str {
        self.described.as_deref().unwrap_or(&self.kind)
    }
    /// The target object it belongs to, if its schema names objects.
    #[must_use]
    pub fn object(&self) -> Option<&str> {
        self.object
            .as_deref()
            .or_else(|| self.name.split_once('.').map(|(o, _)| o))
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

/// One of the target's own objects (a table, a card class, a topic, a message body), as the
/// map groups its fields: what the target calls it and what one of it is made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeObject {
    /// The name its fields carry ([`EdgeField::object`]).
    pub name: String,
    /// What the target calls it, in words.
    pub title: String,
    /// What one of it is made for: a central part or group (`machine`, `reading`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub each: Option<String>,
    /// Why nothing on the map fills it, when something else does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One table a tables-style edge schema proposes a readable name for: its role (`asset.current`,
/// `part.history`, `asset.ids`) and the name proposed. The owner can change the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeTable {
    /// What the table holds, as the output's layout names it: `<entity>.<current|history|ids>`.
    pub role: String,
    /// The readable name proposed.
    pub name: String,
}

/// An edge schema: a two-way profile to the central schema, pack data, versioned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeSchema {
    /// Its id (`sql-context`, `sparkplug-paths`).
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
    #[serde(default)]
    pub field: Vec<EdgeField>,
    /// The tables it proposes readable names for (tables style only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table: Vec<EdgeTable>,
    /// The target's own objects its fields belong to, in the order the map shows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub object: Vec<EdgeObject>,
    /// One shared fields file (`fields/<name>.toml` beside the schemas) this schema takes its
    /// native types, fields and objects from, so outputs that write one body through different
    /// transports keep one copy of its fields and only their own addressing (`style`,
    /// `template`). Resolved when the library loads; a resolved schema names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields_from: Option<String>,
}

/// A shared fields file: the native types, fields and objects of one body, written by more than
/// one transport (each schema keeps its own identity and addressing).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeFields {
    /// Native type names and the central type each reads as.
    #[serde(default)]
    pub native: BTreeMap<String, String>,
    #[serde(default)]
    pub field: Vec<EdgeField>,
    /// The objects the fields belong to.
    #[serde(default)]
    pub object: Vec<EdgeObject>,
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
        Self::parse_with(text, central, settings, |name| {
            Err(Refused::new(format!(
                "edge schema: it takes its fields from `{name}`, read only from the library's folder"
            )))
        })
    }

    /// [`Self::parse`], taking a schema's shared fields file (`fields_from`) from `fields`.
    ///
    /// # Errors
    /// As [`Self::parse`]; a schema that names a fields file and also fields, objects or native
    /// types of its own, or a fields file that does not read.
    pub fn parse_with(
        text: &str,
        central: &Central,
        settings: &Settings,
        fields: impl Fn(&str) -> Result<String, Refused>,
    ) -> Result<Self, Refused> {
        let bounded = |text: &str| -> Result<(), Refused> {
            if text.len() > settings.max_bytes {
                return Err(Refused::new("edge schema: larger than max_bytes"));
            }
            Ok(())
        };
        bounded(text)?;
        let mut schema: Self = kyubi_strict::load(
            text,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| Refused::new(format!("edge schema: {e}")))?;
        if let Some(name) = schema.fields_from.take() {
            if !schema.field.is_empty() || !schema.object.is_empty() || !schema.native.is_empty() {
                return Err(Refused::new(format!(
                    "edge schema {}: takes its fields from `{name}`, so it names none of its own",
                    schema.id
                )));
            }
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(Refused::new(format!(
                    "edge schema {}: a fields file is named by letters, digits and -",
                    schema.id
                )));
            }
            let shared_text = fields(&name)?;
            bounded(&shared_text)?;
            let shared: EdgeFields = kyubi_strict::load(
                &shared_text,
                kyubi_strict::Format::Toml,
                kyubi_strict::Limits::shipped(),
            )
            .map_err(|e| Refused::new(format!("edge fields {name}: {e}")))?;
            schema.native = shared.native;
            schema.field = shared.field;
            schema.object = shared.object;
        }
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
            if !central.has_type(&f.kind) || !central.has_type(f.described()) {
                return Err(Refused::new(format!(
                    "edge schema {id}: {} has an unknown type {} (described as {})",
                    f.name,
                    f.kind,
                    f.described()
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
        let mut objects = BTreeSet::new();
        for o in &self.object {
            let each_known = o
                .each
                .as_deref()
                .is_none_or(|e| central.part(e).is_some() || central.has_group(e));
            if o.name.is_empty()
                || o.title.is_empty()
                || !objects.insert(o.name.as_str())
                || !each_known
            {
                return Err(Refused::new(format!(
                    "edge schema {id}: object {} is empty, twice, or made for an unknown part",
                    o.name
                )));
            }
        }
        // A level of a source's address (in only) is no field of the target's objects.
        if !self.object.is_empty()
            && let Some(f) = self.field.iter().find(|f| {
                f.faces(Direction::Out) && f.object().is_none_or(|o| !objects.contains(o))
            })
        {
            return Err(Refused::new(format!(
                "edge schema {id}: {} belongs to no object it names",
                f.name
            )));
        }
        let mut roles = BTreeSet::new();
        let mut tables = BTreeSet::new();
        for t in &self.table {
            crate::names::role(&t.role)
                .and_then(|()| crate::names::check(&t.name, &settings.names))
                .map_err(|e| Refused::new(format!("edge schema {id}: {e}")))?;
            if !roles.insert(t.role.as_str()) || !tables.insert(t.name.as_str()) {
                return Err(Refused::new(format!(
                    "edge schema {id}: table {} or {} twice",
                    t.role, t.name
                )));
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

    #[must_use]
    pub fn field(&self, name: &str) -> Option<&EdgeField> {
        self.field.iter().find(|f| f.name == name)
    }

    /// The table a role names, if this schema proposes one.
    #[must_use]
    pub fn table(&self, role: &str) -> Option<&EdgeTable> {
        self.table.iter().find(|t| t.role == role)
    }

    /// `id@version`, the name a contract cites.
    #[must_use]
    pub fn cite(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }

    /// The fingerprint a signed contract pins (context/edge/README.md, "Fingerprint"): the
    /// SHA-256, in lower-case hex, of the schema as loaded (a shared fields file resolved into
    /// it) written as JSON in its declared field order, with the words a person reads emptied
    /// (its `title`, each object's `title` and `note`, each field's `guess`). Anything that
    /// changes what a field means on the wire changes it; a reworded title does not.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut canonical = self.clone();
        canonical.title.clear();
        for o in &mut canonical.object {
            o.title.clear();
            o.note = None;
        }
        for f in &mut canonical.field {
            f.guess = None;
        }
        // Strings, numbers, string-keyed maps and lists only: writing it as JSON cannot fail.
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        kyubi_fs::hex::encode(&Sha256::digest(&bytes))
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
            let schema = EdgeSchema::parse_with(&text, central, settings, |name| {
                let file = folder.join("fields").join(format!("{name}.toml"));
                std::fs::read_to_string(&file)
                    .map_err(|e| Refused::new(format!("{}: {e}", file.display())))
            })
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
