//! Grammar inference from example names: each name is cut into runs (letters, digits, other
//! characters); the most common run shape becomes a proposed tag grammar (letters with the
//! alphabet seen, digit counts, separators), checked against every example for its coverage. A
//! proposal for a person to confirm, never applied by itself.
use crate::check::{Model, Severity, check};
use crate::pack::{Case, Class, Grammar, Kind, Segment};
use crate::settings::{Refused, Settings};
use std::collections::{BTreeMap, BTreeSet};

/// A proposed grammar and how much of the examples it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// The grammar, as a pack a person may confirm (its TOML via [`Grammar::to_toml`]).
    pub grammar: Grammar,
    /// The pattern in words, e.g. `[A-Z]{2,3} "-" [0-9]{3}`.
    pub pattern: String,
    /// Examples the grammar reads without an error.
    pub covered: usize,
    /// Examples given.
    pub total: usize,
    /// Examples it does not read, at most the settings' suggestions.
    pub outliers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Run {
    Letters,
    Digits,
    Other(char),
}

fn runs(name: &str) -> Vec<(Run, String)> {
    let mut out: Vec<(Run, String)> = Vec::new();
    for c in name.chars() {
        let kind = if c.is_alphabetic() {
            Run::Letters
        } else if c.is_ascii_digit() {
            Run::Digits
        } else {
            Run::Other(c)
        };
        match out.last_mut() {
            Some((last, text)) if *last == kind && !matches!(kind, Run::Other(_)) => text.push(c),
            _ => out.push((kind, String::from(c))),
        }
    }
    out
}

/// Propose a grammar named `name` from `examples`.
///
/// # Errors
/// Fewer examples than the settings ask for, or none with letters or digits.
pub fn infer(name: &str, examples: &[String], settings: &Settings) -> Result<Proposal, Refused> {
    if examples.len() < settings.infer_examples {
        return Err(Refused(format!(
            "{} examples given; at least {} are needed to propose a pattern",
            examples.len(),
            settings.infer_examples
        )));
    }
    let mut shapes: BTreeMap<Vec<Run>, Vec<Vec<(Run, String)>>> = BTreeMap::new();
    for example in examples.iter().filter(|e| e.len() <= settings.text_bytes) {
        let cut = runs(example);
        shapes
            .entry(cut.iter().map(|(r, _)| *r).collect())
            .or_default()
            .push(cut);
    }
    let Some((shape, members)) = shapes
        .into_iter()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(&a.0)))
    else {
        return Err(Refused("no example to learn from".into()));
    };
    let mut segments = Vec::new();
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut pattern = Vec::new();
    let mut before: Vec<String> = Vec::new();
    let mut upper = true;
    let mut lower = true;
    for (at, run) in shape.iter().enumerate() {
        let texts: Vec<&String> = members.iter().map(|m| &m[at].1).collect();
        let lengths: BTreeSet<usize> = texts.iter().map(|t| t.chars().count()).collect();
        let (min, max) = (
            *lengths.first().unwrap_or(&1),
            *lengths.last().unwrap_or(&1),
        );
        let range = if min == max {
            format!("{{{min}}}")
        } else {
            format!("{{{min},{max}}}")
        };
        match run {
            Run::Other(c) => {
                before = vec![c.to_string()];
                pattern.push(format!("{:?}", c.to_string()));
            }
            Run::Letters => {
                let table = format!("letters-{}", segments.len() + 1);
                let seen: BTreeSet<char> = texts.iter().flat_map(|t| t.chars()).collect();
                upper &= seen.iter().all(|c| !c.is_lowercase());
                lower &= seen.iter().all(|c| !c.is_uppercase());
                tables.insert(
                    table.clone(),
                    seen.iter()
                        .map(|c| (c.to_string(), String::new()))
                        .collect(),
                );
                pattern.push(format!("[{}]{range}", seen.iter().collect::<String>()));
                segments.push(Segment {
                    name: format!("letters {}", segments.len() + 1),
                    class: Class::Letters,
                    from: Some(table),
                    min,
                    max,
                    optional: false,
                    before: std::mem::take(&mut before),
                });
            }
            Run::Digits => {
                pattern.push(format!("[0-9]{range}"));
                segments.push(Segment {
                    name: format!("number {}", segments.len() + 1),
                    class: Class::Digits,
                    from: None,
                    min,
                    max,
                    optional: false,
                    before: std::mem::take(&mut before),
                });
            }
        }
    }
    if segments.is_empty() {
        return Err(Refused("the examples hold no letters or digits".into()));
    }
    let grammar = Grammar {
        name: name.to_owned(),
        version: "0.1.0".to_owned(),
        licence: "proposed: confirm before use".to_owned(),
        cites: vec![format!("inferred from {} examples", examples.len())],
        kind: Kind::Tag,
        case: if upper {
            Case::Upper
        } else if lower {
            Case::Lower
        } else {
            Case::Any
        },
        tables,
        segments,
        tags: None,
        units: None,
    };
    // A trailing separator is part of the pattern only in words; the grammar is checked as a pack.
    let grammar = Grammar::parse(&grammar.to_toml()?, settings)?;
    let empty = Model::default();
    let mut covered = 0;
    let mut outliers = Vec::new();
    for example in examples {
        let read = check(&grammar, &empty, settings, example, example.len());
        if read
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            if outliers.len() < settings.suggestions {
                outliers.push(example.clone());
            }
        } else {
            covered += 1;
        }
    }
    Ok(Proposal {
        grammar,
        pattern: pattern.join(" "),
        covered,
        total: examples.len(),
        outliers,
    })
}
