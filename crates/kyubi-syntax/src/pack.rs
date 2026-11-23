//! Grammar packs: data, never code. A pack is one TOML file: its name, version, licence and the
//! standard it cites, whether a text is one word (a tag) or words (a sentence), its tables of
//! tokens with their meanings, and its segments in order. A company writes its own pack the same
//! way; nothing here knows ISA-5.1 or any word.
use crate::settings::{Refused, Settings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// How a grammar reads a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// One word whose parts follow each other, perhaps with separators (an instrument tag).
    Tag,
    /// Words separated by spaces, one segment per word (a rule sentence).
    Sentence,
    /// Free text (a rule as written, a question to Ask): every word that looks like a tag is
    /// read with the `tags` grammar and the model, every unit against the `units` table.
    Scan,
}

/// What a segment holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Single characters from a table, `min` to `max` of them.
    Letters,
    /// Decimal digits, `min` to `max` of them.
    Digits,
    /// One word from a table.
    Word,
    /// One of the model's real names.
    Name,
    /// A decimal number.
    Number,
    /// A unit from a table (an unknown one is said, not refused).
    Unit,
}

/// Letter case a pack writes its letters in (a different case is said, not refused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    /// Upper case.
    Upper,
    /// Lower case.
    Lower,
    /// Either.
    Any,
}

/// One part of a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// Its name (shown with each token).
    pub name: String,
    /// What it holds.
    pub class: Class,
    /// The table its tokens come from (letters, word, unit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Fewest repetitions (letters, digits).
    #[serde(default = "one")]
    pub min: usize,
    /// Most repetitions (letters, digits).
    #[serde(default = "one")]
    pub max: usize,
    /// Whether it may be left out.
    #[serde(default)]
    pub optional: bool,
    /// Separators allowed before it in a tag (`""` for none); empty means none needed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
}

fn one() -> usize {
    1
}

/// A grammar pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grammar {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence.
    pub licence: String,
    /// What it follows (a standard, a company's naming rule).
    #[serde(default)]
    pub cites: Vec<String>,
    /// One word or words.
    pub kind: Kind,
    /// The case its letters are written in.
    #[serde(default = "any")]
    pub case: Case,
    /// Tables of tokens and their meanings.
    #[serde(default)]
    pub tables: BTreeMap<String, BTreeMap<String, String>>,
    /// The segments, in order.
    #[serde(rename = "segment", default)]
    pub segments: Vec<Segment>,
    /// A scan's grammar for the tag-like words it finds (a pack name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<String>,
    /// A scan's table of units, written as the site writes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<String>,
}

fn any() -> Case {
    Case::Any
}

impl Grammar {
    /// A pack from its text, checked whole.
    ///
    /// # Errors
    /// Too large, not TOML, an unknown key, or a contradiction (named in the error).
    pub fn parse(text: &str, settings: &Settings) -> Result<Self, Refused> {
        Self::parse_as(text, kyubi_strict::Format::Toml, settings)
    }

    /// A pack from its text in either form a person writes (strict YAML or TOML), checked whole.
    ///
    /// # Errors
    /// Too large, not that form, an unknown key, or a contradiction (named in the error).
    pub fn parse_as(
        text: &str,
        format: kyubi_strict::Format,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        if text.len() > settings.pack_bytes {
            return Err(Refused(format!(
                "grammar pack is {} bytes, more than {}",
                text.len(),
                settings.pack_bytes
            )));
        }
        let grammar: Self = kyubi_strict::load(text, format, kyubi_strict::Limits::shipped())
            .map_err(|e| Refused(format!("grammar pack: {e}")))?;
        grammar.check(settings)?;
        Ok(grammar)
    }

    /// A pack from a file.
    ///
    /// # Errors
    /// It cannot be read or is refused.
    pub fn load(path: &Path, settings: &Settings) -> Result<Self, Refused> {
        let format = kyubi_strict::Format::of(path).ok_or_else(|| {
            Refused(format!(
                "{}: a grammar pack is .yaml or .toml",
                path.display()
            ))
        })?;
        let text = std::fs::read_to_string(path)
            .map_err(|e| Refused(format!("{}: {e}", path.display())))?;
        Self::parse_as(&text, format, settings)
            .map_err(|e| Refused(format!("{}: {e}", path.display())))
    }

    /// The pack named `name` in `folder` (`<name>.toml`), its name matching.
    ///
    /// # Errors
    /// No such pack, a name that is not a plain file name, or the pack is refused.
    pub fn named(folder: &Path, name: &str, settings: &Settings) -> Result<Self, Refused> {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
            || name.starts_with('.')
        {
            return Err(Refused(format!("grammar {name:?} is not a pack name")));
        }
        let yaml = folder.join(format!("{name}.yaml"));
        let path = if yaml.is_file() {
            yaml
        } else {
            folder.join(format!("{name}.toml"))
        };
        let grammar = Self::load(&path, settings)?;
        if grammar.name != name {
            return Err(Refused(format!(
                "pack file {} calls itself {}",
                path.display(),
                grammar.name
            )));
        }
        Ok(grammar)
    }

    /// The pack written back as TOML (for an inferred grammar a person confirms).
    ///
    /// # Errors
    /// Never for a checked grammar.
    pub fn to_toml(&self) -> Result<String, Refused> {
        toml::to_string(self).map_err(|e| Refused(format!("grammar pack: {e}")))
    }

    /// The table a segment reads, when it has one.
    pub fn table(&self, segment: &Segment) -> Option<&BTreeMap<String, String>> {
        segment.from.as_ref().and_then(|t| self.tables.get(t))
    }

    fn check(&self, settings: &Settings) -> Result<(), Refused> {
        let fail = |why: String| Err(Refused(format!("grammar {}: {why}", self.name)));
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return fail("a pack names itself and its version".into());
        }
        if self.kind == Kind::Scan {
            if !self.segments.is_empty() {
                return fail("a scan reads words, it has no segments".into());
            }
            if self.tags.as_deref().is_none_or(str::is_empty) {
                return fail("a scan names the grammar of its tags (`tags`)".into());
            }
            if let Some(units) = &self.units
                && !self.tables.contains_key(units)
            {
                return fail(format!("units table {units}, which the pack does not have"));
            }
        } else if self.tags.is_some() || self.units.is_some() {
            return fail("`tags` and `units` are for a scan".into());
        }
        if self.segments.is_empty() && self.kind != Kind::Scan {
            return fail("no segment".into());
        }
        if self.segments.len() > settings.segments {
            return fail(format!("more than {} segments", settings.segments));
        }
        for (name, table) in &self.tables {
            if table.is_empty() {
                return fail(format!("table {name} is empty"));
            }
            if table.len() > settings.table_entries {
                return fail(format!(
                    "table {name} has more than {} entries",
                    settings.table_entries
                ));
            }
            if let Some(bad) = table
                .keys()
                .find(|k| k.is_empty() || k.chars().any(char::is_whitespace))
            {
                return fail(format!(
                    "table {name}: token {bad:?} is empty or holds a space"
                ));
            }
        }
        if self.kind != Kind::Scan && !self.segments.iter().any(|s| !s.optional) {
            return fail("every segment is optional: an empty text would pass".into());
        }
        for segment in &self.segments {
            let at = &segment.name;
            if segment.name.trim().is_empty() {
                return fail("a segment without a name".into());
            }
            if segment.min > segment.max || segment.max == 0 {
                return fail(format!(
                    "segment {at}: min {} and max {} do not make a range",
                    segment.min, segment.max
                ));
            }
            let needs_table = matches!(segment.class, Class::Letters | Class::Word | Class::Unit);
            match (&segment.from, needs_table) {
                (None, true) => return fail(format!("segment {at} reads no table")),
                (Some(t), true) if !self.tables.contains_key(t) => {
                    return fail(format!(
                        "segment {at} reads table {t}, which the pack does not have"
                    ));
                }
                (Some(_), false) => return fail(format!("segment {at} is not read from a table")),
                _ => {}
            }
            if segment.class == Class::Letters
                && let Some(table) = self.table(segment)
                && let Some(bad) = table.keys().find(|k| k.chars().count() != 1)
            {
                return fail(format!(
                    "segment {at} takes letters, its table holds {bad:?}"
                ));
            }
            match self.kind {
                Kind::Tag
                    if matches!(
                        segment.class,
                        Class::Word | Class::Name | Class::Number | Class::Unit
                    ) =>
                {
                    return fail(format!("segment {at}: a tag is letters and digits"));
                }
                Kind::Sentence if !segment.before.is_empty() => {
                    return fail(format!(
                        "segment {at}: words are separated by spaces, not `before`"
                    ));
                }
                Kind::Sentence if matches!(segment.class, Class::Letters | Class::Digits) => {
                    return fail(format!(
                        "segment {at}: a sentence is words, names, numbers and units"
                    ));
                }
                _ => {}
            }
            if segment
                .before
                .iter()
                .any(|s| s.chars().any(|c| c.is_control() || c.is_alphanumeric()))
            {
                return fail(format!(
                    "segment {at}: a separator is punctuation or a space"
                ));
            }
        }
        Ok(())
    }
}
