use crate::Refused;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const CENTRAL: &str = include_str!("../central.toml");

/// A group of central parts an output card accepts (`reading`, `has_part`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Its name.
    pub name: String,
    /// What it is, in plain words.
    pub meaning: String,
    /// Its parts name things (where a thing is): a source field mapped into one is closed by
    /// the names a person confirmed, so a name not among them waits unplaced (a renamed
    /// device) instead of making a new thing.
    #[serde(default)]
    pub closed: bool,
}

/// One part of the central schema (`site`, `value`, `parent`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Its name.
    pub name: String,
    /// The group it belongs to.
    pub group: String,
    /// Its central type.
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    types: Vec<String>,
    group: Vec<Group>,
    part: Vec<Part>,
}

/// Kyubi's one central schema: fixed, always present, chosen by nobody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Central {
    types: BTreeSet<String>,
    groups: Vec<Group>,
    parts: BTreeMap<String, Part>,
}

impl Central {
    /// The central schema Kyubi ships with.
    ///
    /// # Errors
    /// The shipped file does not read (a build fault, caught by the tests).
    pub fn shipped() -> Result<Self, Refused> {
        let file: File = kyubi_strict::load(
            CENTRAL,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| Refused::new(format!("central schema: {e}")))?;
        let types: BTreeSet<String> = file.types.into_iter().collect();
        let names: BTreeSet<&str> = file.group.iter().map(|g| g.name.as_str()).collect();
        let mut parts = BTreeMap::new();
        for part in file.part {
            if !names.contains(part.group.as_str()) || !types.contains(&part.kind) {
                return Err(Refused::new(format!(
                    "central schema: part {} names an unknown group or type",
                    part.name
                )));
            }
            if parts.insert(part.name.clone(), part).is_some() {
                return Err(Refused::new("central schema: a part is named twice"));
            }
        }
        Ok(Self {
            types,
            groups: file.group,
            parts,
        })
    }

    /// Its groups, in order.
    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// One part by name.
    #[must_use]
    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.get(name)
    }

    /// Every part.
    pub fn parts(&self) -> impl Iterator<Item = &Part> {
        self.parts.values()
    }

    /// Whether `part`'s group is closed (see [`Group::closed`]).
    #[must_use]
    pub fn closed(&self, part: &str) -> bool {
        self.part(part)
            .and_then(|p| self.groups.iter().find(|g| g.name == p.group))
            .is_some_and(|g| g.closed)
    }

    /// Whether `name` is a group.
    #[must_use]
    pub fn has_group(&self, name: &str) -> bool {
        self.groups.iter().any(|g| g.name == name)
    }

    /// Whether `kind` is a central type.
    #[must_use]
    pub fn has_type(&self, kind: &str) -> bool {
        self.types.contains(kind)
    }

    /// Whether a value of type `from` can fill a field of type `into`: the same type, or a whole
    /// number into a number field.
    #[must_use]
    pub fn fits(from: &str, into: &str) -> bool {
        from == into || (from == "integer" && into == "number")
    }
}
