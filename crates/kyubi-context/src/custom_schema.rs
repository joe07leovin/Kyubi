//! Custom schemas: one model, many ways to name it. A schema is data (`schemas/<id>.toml`
//! beside the configuration): a template over what the model knows about a signal (its levels,
//! name, measure, role, owner, device, address, unit) and how each value is written. Every
//! output and API face picks one schema; the names of a schema are a read side of the confirmed
//! model, kept current by applying only the signals that changed, and a reverse table maps a
//! name back to its one signal.

use crate::mapping::ChannelMapping;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// How each value is written into a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    /// As the model has it.
    AsIs,
    /// Lower case.
    Lower,
    /// Lower case, every other run of characters one `_`.
    Snake,
    /// Lower case, every other run of characters one `-`.
    Kebab,
}

/// One schema, as its file says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    /// Identity: lower case letters, digits and `-`.
    pub id: String,
    /// What people call it.
    pub title: String,
    /// The name, with `{field}` slots: a level id of the site's schema pack, or `signal`,
    /// `measure`, `role`, `owner`, `device`, `address`, `unit`.
    pub template: String,
    /// How each value is written.
    pub case: Case,
    /// The longest name, in bytes.
    pub max_bytes: usize,
}

/// Why a schema or a name was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SchemaError {
    /// The schema's file is not valid.
    #[error("schema {file}: {reason}")]
    File {
        /// The file.
        file: String,
        /// Why.
        reason: String,
    },
    /// A signal cannot be named in a schema.
    #[error("schema {schema}: {signal} cannot be named: {reason}")]
    Signal {
        /// The schema.
        schema: String,
        /// The signal (device/address).
        signal: String,
        /// Why.
        reason: String,
    },
    /// Two signals would get one name.
    #[error("schema {schema}: {first} and {second} would both be named {name}")]
    Duplicate {
        /// The schema.
        schema: String,
        /// The name.
        name: String,
        /// One signal.
        first: String,
        /// The other.
        second: String,
    },
}

/// A signal's identity: its device and address.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Signal {
    /// Device id.
    pub device: String,
    /// Address.
    pub address: String,
}

impl std::fmt::Display for Signal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.device, self.address)
    }
}

impl Signal {
    /// The signal of a confirmed mapping row.
    pub fn of(row: &ChannelMapping) -> Self {
        Self {
            device: row.device.to_string(),
            address: row.address.to_string(),
        }
    }
}

fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

/// Characters a value may not bring into a name: wildcards and slots.
const REFUSED: [char; 4] = ['#', '+', '{', '}'];

impl Schema {
    /// Read and check one schema file.
    ///
    /// # Errors
    /// The file is over `max_file_bytes`, not valid, or its id, template or bound is refused.
    pub fn read(path: &Path, max_file_bytes: usize) -> Result<Self, SchemaError> {
        let file = path.display().to_string();
        let refused = |reason: String| SchemaError::File {
            file: file.clone(),
            reason,
        };
        let bytes = std::fs::read(path).map_err(|e| refused(e.to_string()))?;
        if bytes.len() > max_file_bytes {
            return Err(refused(format!("over {max_file_bytes} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| refused("not UTF-8 text".into()))?;
        Self::parse(&text).map_err(|e| match e {
            SchemaError::File { reason, .. } => refused(reason),
            other => other,
        })
    }

    /// Check a schema given as text (a file, an upload or a draft).
    ///
    /// # Errors
    /// The text is not a schema, or its id, template or bound is refused.
    pub fn parse(text: &str) -> Result<Self, SchemaError> {
        let refused = |reason: String| SchemaError::File {
            file: "<text>".into(),
            reason,
        };
        let schema: Self = toml::from_str(text).map_err(|e| refused(e.message().to_owned()))?;
        if !plain_id(&schema.id) {
            return Err(refused(format!(
                "{:?} is not a schema id (a-z, 0-9, -)",
                schema.id
            )));
        }
        if schema.title.trim().is_empty() || schema.title.chars().any(char::is_control) {
            return Err(refused(
                "the title is empty or holds a control character".into(),
            ));
        }
        if schema.max_bytes == 0 {
            return Err(refused("max_bytes must be above zero".into()));
        }
        let slots = slots(&schema.template).map_err(refused)?;
        if slots.is_empty() {
            return Err(refused("the template names no field".into()));
        }
        Ok(schema)
    }

    /// The name of `row` in this schema.
    ///
    /// # Errors
    /// A field the template names is missing for the signal, a value holds a refused
    /// character, or the name is over `max_bytes`.
    pub fn name(&self, row: &ChannelMapping) -> Result<String, SchemaError> {
        let refused = |reason: String| SchemaError::Signal {
            schema: self.id.clone(),
            signal: Signal::of(row).to_string(),
            reason,
        };
        let fields = fields(row);
        let mut out = String::new();
        let mut rest = self.template.as_str();
        while let Some((literal, tail)) = rest.split_once('{') {
            let Some((key, after)) = tail.split_once('}') else {
                return Err(refused("unclosed slot".into()));
            };
            let value = fields
                .get(key)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| refused(format!("the model has no {key} for it")))?;
            if value
                .chars()
                .any(|c| c.is_control() || REFUSED.contains(&c))
            {
                return Err(refused(format!(
                    "its {key} holds a character a name cannot carry"
                )));
            }
            out.push_str(literal);
            out.push_str(&written(value, self.case));
            rest = after;
        }
        out.push_str(rest);
        if out.len() > self.max_bytes {
            return Err(refused(format!(
                "the name is over {} bytes",
                self.max_bytes
            )));
        }
        Ok(out)
    }
}

fn slots(template: &str) -> Result<Vec<String>, String> {
    let mut slots = Vec::new();
    let mut rest = template;
    while let Some((literal, tail)) = rest.split_once('{') {
        if literal.contains('}') {
            return Err("a closing brace without an opening one".into());
        }
        let (key, after) = tail.split_once('}').ok_or("an unclosed slot")?;
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("{{{key}}} is not a field name"));
        }
        slots.push(key.to_owned());
        rest = after;
    }
    if rest.contains('}') {
        return Err("a closing brace without an opening one".into());
    }
    Ok(slots)
}

/// What the model knows about a signal, by field name.
fn fields(row: &ChannelMapping) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    fields.insert("device".into(), row.device.to_string());
    fields.insert("address".into(), row.address.to_string());
    if let Some(unit) = &row.uom_ucum {
        fields.insert("unit".into(), unit.clone());
    }
    if let Some(measure) = &row.measure {
        fields.insert("measure".into(), measure.clone());
    }
    if let Some(context) = &row.path {
        for level in context.path.components() {
            fields.insert(level.id.clone(), level.segment.clone());
        }
        let signal = context
            .name
            .clone()
            .or_else(|| context.path.components().last().map(|l| l.segment.clone()));
        for (key, value) in [
            ("signal", signal),
            ("role", context.role.clone()),
            ("owner", context.owner.clone()),
        ] {
            if let Some(value) = value {
                fields.entry(key.into()).or_insert(value);
            }
        }
    }
    fields
}

fn written(value: &str, case: Case) -> String {
    let joined = |sep: char| {
        let mut out = String::new();
        for c in value.chars() {
            if c.is_alphanumeric() {
                out.extend(c.to_lowercase());
            } else if !out.is_empty() && !out.ends_with(sep) {
                out.push(sep);
            }
        }
        out.trim_end_matches(sep).to_owned()
    };
    match case {
        Case::AsIs => value.to_owned(),
        Case::Lower => value.to_lowercase(),
        Case::Snake => joined('_'),
        Case::Kebab => joined('-'),
    }
}

/// Every `*.toml` schema in `dir`, by id; an absent folder holds none.
///
/// # Errors
/// A file is refused, a folder holds more than `max_schemas`, or two files share an id.
pub fn read_dir(
    dir: &Path,
    max_schemas: usize,
    max_file_bytes: usize,
) -> Result<BTreeMap<String, Schema>, SchemaError> {
    let mut schemas = BTreeMap::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(schemas),
        Err(e) => {
            return Err(SchemaError::File {
                file: dir.display().to_string(),
                reason: e.to_string(),
            });
        }
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    if paths.len() > max_schemas {
        return Err(SchemaError::File {
            file: dir.display().to_string(),
            reason: format!("more than {max_schemas} schemas"),
        });
    }
    for path in paths {
        let schema = Schema::read(&path, max_file_bytes)?;
        if path.file_stem().and_then(|s| s.to_str()) != Some(schema.id.as_str()) {
            return Err(SchemaError::File {
                file: path.display().to_string(),
                reason: format!("holds the schema {}; name it {}.toml", schema.id, schema.id),
            });
        }
        if schemas.contains_key(&schema.id) {
            return Err(SchemaError::File {
                file: path.display().to_string(),
                reason: format!("a second schema with the id {}", schema.id),
            });
        }
        schemas.insert(schema.id.clone(), schema);
    }
    Ok(schemas)
}

/// The names of one schema: each signal's name, and each name's one signal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    by_signal: BTreeMap<Signal, String>,
    by_name: BTreeMap<String, Signal>,
}

impl Names {
    /// Name every row; refused when a row cannot be named or two rows share a name.
    ///
    /// # Errors
    /// The first refused row or shared name.
    pub fn build(schema: &Schema, rows: &[ChannelMapping]) -> Result<Self, SchemaError> {
        let mut names = Self::default();
        names.apply(schema, rows, &[])?;
        Ok(names)
    }

    /// Apply only what changed: rows added or changed (named again), and signals removed.
    /// Nothing changes when one of them is refused.
    ///
    /// # Errors
    /// A changed row cannot be named, or its name is another signal's.
    pub fn apply(
        &mut self,
        schema: &Schema,
        changed: &[ChannelMapping],
        removed: &[Signal],
    ) -> Result<(), SchemaError> {
        let mut next = self.clone();
        for signal in removed {
            if let Some(name) = next.by_signal.remove(signal) {
                next.by_name.remove(&name);
            }
        }
        for row in changed {
            let signal = Signal::of(row);
            if let Some(old) = next.by_signal.remove(&signal) {
                next.by_name.remove(&old);
            }
        }
        for row in changed {
            let signal = Signal::of(row);
            let name = schema.name(row)?;
            if let Some(first) = next.by_name.get(&name) {
                return Err(SchemaError::Duplicate {
                    schema: schema.id.clone(),
                    name,
                    first: first.to_string(),
                    second: signal.to_string(),
                });
            }
            next.by_name.insert(name.clone(), signal.clone());
            next.by_signal.insert(signal, name);
        }
        *self = next;
        Ok(())
    }

    /// A signal's name.
    pub fn name(&self, signal: &Signal) -> Option<&str> {
        self.by_signal.get(signal).map(String::as_str)
    }

    /// The one signal a name arriving in this schema means.
    pub fn signal(&self, name: &str) -> Option<&Signal> {
        self.by_name.get(name)
    }

    /// Names, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Signal)> {
        self.by_name.iter().map(|(n, s)| (n.as_str(), s))
    }

    /// How many signals are named.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Whether no signal is named.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

#[cfg(test)]
#[path = "custom_schema_tests.rs"]
mod tests;
