//! A site's naming pattern, read from its tag names: the separator, the positions, each
//! position's values with how many tags carry them (and their usual unit), and which positions
//! are "letter = type, number = which one" (P101, V201). A person says what each position is
//! (a level of the site's schema, or ignore) and what each value means; a tag then fits when
//! every part has a meaning, and is placed at the meanings in order. Nothing here names a level,
//! a letter or a word: positions, values and meanings are the site's.
use crate::settings::{Refused, Settings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One tag as the pattern reads it.
#[derive(Debug, Clone, Copy)]
pub struct Named<'a> {
    /// The source's own name.
    pub name: &'a str,
    /// Its unit, when the mapping knows it.
    pub unit: Option<&'a str>,
}

/// One value of a position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    /// The value (for a typed position, its letters).
    pub value: String,
    /// Tags that carry it.
    pub count: u64,
    /// The unit every one of those tags has, when they share one.
    pub unit: Option<String>,
}

/// One position as read from the names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    /// Letters for the type, digits for which one (P101).
    pub typed: bool,
    /// Distinct values (for a typed position, distinct whole parts: machines).
    pub distinct: u64,
    /// Values, most common first, at most the settings' `pattern_values`.
    pub values: Vec<Value>,
    /// Values past that bound.
    pub not_shown: u64,
}

/// The pattern read from a site's names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    /// The separator between positions.
    pub separator: String,
    /// One name that has every position, as an example.
    pub example: String,
    /// Names that have the pattern's positions (the counts below are of these).
    pub patterned: u64,
    /// The positions.
    pub positions: Vec<Learned>,
}

/// What a person says one position is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    /// The level it fills (a schema column), or empty to ignore it.
    pub role: String,
    /// Letters for the type, digits for which one.
    pub typed: bool,
    /// Value (or type letters) to meaning.
    pub meanings: BTreeMap<String, String>,
}

/// A naming pattern as a person confirmed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// The separator between positions.
    pub separator: String,
    /// The positions, in order.
    pub positions: Vec<Position>,
}

/// Why a tag does not fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Misfit {
    /// It has another number of parts.
    Parts(usize),
    /// A part has no meaning yet (position, from 1).
    Unknown(usize, String),
}

impl std::fmt::Display for Misfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parts(n) => write!(f, "{n} parts, not the pattern's"),
            Self::Unknown(at, part) => write!(f, "{part} in position {at} has no meaning yet"),
        }
    }
}

/// Letters then digits, both present (P101): the letters and the digits.
fn typed_parts(part: &str) -> Option<(&str, &str)> {
    let cut = part.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = part.split_at(cut);
    (!letters.is_empty()
        && letters.chars().all(char::is_alphabetic)
        && digits.chars().all(|c| c.is_ascii_digit()))
    .then_some((letters, digits))
}

/// The separator most of `names` hold (the punctuation most of them share), learned from the
/// names themselves: nothing here assumes `/`, `.` or `-`. `None` when there is none.
pub fn separator<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut held: BTreeMap<char, usize> = BTreeMap::new();
    for name in names {
        let mut seen: Vec<char> = name
            .chars()
            .filter(|c| !c.is_alphanumeric() && !c.is_whitespace())
            .collect();
        seen.sort_unstable();
        seen.dedup();
        for c in seen {
            *held.entry(c).or_default() += 1;
        }
    }
    held.iter()
        .max_by_key(|(c, n)| (**n, std::cmp::Reverse(**c)))
        .map(|(c, _)| c.to_string())
}

/// `name`'s parts at `separator`, empty parts dropped; the whole name when it has none.
pub fn parts(name: &str, separator: Option<&str>) -> Vec<String> {
    match separator {
        Some(sep) if !sep.is_empty() && name.contains(sep) => name
            .split(sep)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => vec![name.to_owned()],
    }
}

/// Read the pattern of `names`; `None` when no separator splits most of them alike.
pub fn read(names: &[Named<'_>], settings: &Settings) -> Option<Reading> {
    // The separator: the punctuation most names hold; of those held alike, the one that splits
    // them into the most parts (`/` in `Group/node-1/Pump/Speed`, not the `-` inside a part).
    let mut held: BTreeMap<char, (usize, usize)> = BTreeMap::new();
    for named in names {
        let mut seen: Vec<char> = named
            .name
            .chars()
            .filter(|c| !c.is_alphanumeric() && !c.is_whitespace())
            .collect();
        seen.sort_unstable();
        let all = seen.clone();
        seen.dedup();
        for c in seen {
            let entry = held.entry(c).or_default();
            entry.0 += 1;
            entry.1 += all.iter().filter(|x| **x == c).count();
        }
    }
    let separator = held
        .iter()
        .max_by_key(|(c, (n, times))| (*n, *times, std::cmp::Reverse(**c)))?
        .0
        .to_string();
    // The usual number of parts.
    let mut lengths: BTreeMap<usize, usize> = BTreeMap::new();
    for named in names {
        *lengths
            .entry(named.name.split(separator.as_str()).count())
            .or_default() += 1;
    }
    let parts = *lengths
        .iter()
        .max_by_key(|(len, n)| (**n, std::cmp::Reverse(**len)))?
        .0;
    if parts < 2 {
        return None;
    }
    let alike: Vec<Vec<&str>> = names
        .iter()
        .map(|n| n.name.split(separator.as_str()).collect::<Vec<_>>())
        .filter(|p| p.len() == parts && p.iter().all(|s| !s.is_empty()))
        .collect();
    let example = names
        .iter()
        .find(|n| n.name.split(separator.as_str()).count() == parts)?
        .name
        .to_owned();
    let mut positions = Vec::with_capacity(parts);
    for at in 0..parts {
        let mut whole: BTreeMap<&str, usize> = BTreeMap::new();
        for p in &alike {
            *whole.entry(p[at]).or_default() += 1;
        }
        let typed_share = whole.keys().filter(|v| typed_parts(v).is_some()).count();
        let typed = whole.len() > settings.typed_distinct && typed_share * 2 > whole.len();
        let mut counts: BTreeMap<String, (u64, BTreeMap<&str, u64>)> = BTreeMap::new();
        for (p, named) in alike.iter().zip(names.iter().filter(|n| {
            let split: Vec<&str> = n.name.split(separator.as_str()).collect();
            split.len() == parts && split.iter().all(|s| !s.is_empty())
        })) {
            let key = if typed {
                typed_parts(p[at]).map_or(p[at], |(l, _)| l)
            } else {
                p[at]
            };
            let entry = counts.entry(key.to_owned()).or_default();
            entry.0 += 1;
            if let Some(unit) = named.unit {
                *entry.1.entry(unit).or_default() += 1;
            }
        }
        let mut values: Vec<Value> = counts
            .into_iter()
            .map(|(value, (count, units))| Value {
                value,
                count,
                // A value's unit only when every tag with it has the same one (SPD: rpm); an area's
                // tags have many units, and none is the area's.
                unit: (units.len() == 1 && units.values().sum::<u64>() == count)
                    .then(|| units.into_keys().next().map(str::to_owned))
                    .flatten(),
            })
            .collect();
        values.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        let not_shown = values.len().saturating_sub(settings.pattern_values) as u64;
        values.truncate(settings.pattern_values);
        positions.push(Learned {
            typed,
            distinct: whole.len() as u64,
            values,
            not_shown,
        });
    }
    Some(Reading {
        separator,
        example,
        patterned: alike.len() as u64,
        positions,
    })
}

impl Reading {
    /// The pattern as first read: every position ignored, each value its own meaning (a person
    /// names the positions and corrects the meanings).
    pub fn proposed(&self) -> Pattern {
        Pattern {
            separator: self.separator.clone(),
            positions: self
                .positions
                .iter()
                .map(|p| Position {
                    role: String::new(),
                    typed: p.typed,
                    meanings: p
                        .values
                        .iter()
                        .map(|v| (v.value.clone(), v.value.clone()))
                        .collect(),
                })
                .collect(),
        }
    }
}

impl Pattern {
    /// Checked against the settings: a separator, at most `segments` positions, bounded
    /// meanings, plain text only.
    ///
    /// # Errors
    /// What is wrong, by name.
    pub fn check(&self, settings: &Settings) -> Result<(), Refused> {
        let plain = |t: &str| !t.chars().any(char::is_control) && t.len() <= settings.name_chars;
        if self.separator.is_empty() || !plain(&self.separator) {
            return Err(Refused("a pattern has a separator".into()));
        }
        if self.positions.len() < 2 || self.positions.len() > settings.segments {
            return Err(Refused(format!(
                "a pattern has 2 to {} positions",
                settings.segments
            )));
        }
        for (at, p) in self.positions.iter().enumerate() {
            if p.meanings.len() > settings.table_entries {
                return Err(Refused(format!(
                    "position {} has more than {} meanings",
                    at + 1,
                    settings.table_entries
                )));
            }
            if !plain(&p.role)
                || p.meanings
                    .iter()
                    .any(|(k, v)| k.is_empty() || !plain(k) || v.trim().is_empty() || !plain(v))
            {
                return Err(Refused(format!(
                    "position {}: a value or meaning is empty or not plain text",
                    at + 1
                )));
            }
        }
        Ok(())
    }

    /// Where `name` goes: (level, meaning) for each position that is not ignored, in order.
    ///
    /// # Errors
    /// It does not fit, and why.
    pub fn place(&self, name: &str) -> Result<Vec<(String, String)>, Misfit> {
        let parts: Vec<&str> = name.split(self.separator.as_str()).collect();
        if parts.len() != self.positions.len() {
            return Err(Misfit::Parts(parts.len()));
        }
        let mut out = Vec::new();
        for (at, (part, position)) in parts.iter().zip(&self.positions).enumerate() {
            let meaning = if position.typed {
                typed_parts(part).and_then(|(letters, digits)| {
                    position
                        .meanings
                        .get(letters)
                        .map(|m| format!("{m} {digits}"))
                })
            } else {
                position.meanings.get(*part).cloned()
            };
            let Some(meaning) = meaning else {
                return Err(Misfit::Unknown(at + 1, (*part).to_owned()));
            };
            if !position.role.is_empty() {
                out.push((position.role.clone(), meaning));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod parts_tests {
    use super::*;

    #[test]
    fn a_source_s_own_separator_splits_its_names_into_parts() {
        let names = [
            "Burnaby/PLC1/GAA3/MAA1/waterPressurePV",
            "Burnaby/PLC1/GAA4/TAC2/PV",
        ];
        assert_eq!(separator(names).as_deref(), Some("/"));
        assert_eq!(
            parts(names[0], Some("/")),
            ["Burnaby", "PLC1", "GAA3", "MAA1", "waterPressurePV"]
        );
        let dashed = ["DUB-PK1-P101-SPD", "DUB-PK1-M121-TMP"];
        assert_eq!(separator(dashed).as_deref(), Some("-"));
        assert_eq!(parts("plain", None), ["plain"]);
        assert_eq!(parts("a//b", Some("/")), ["a", "b"]);
    }
}
