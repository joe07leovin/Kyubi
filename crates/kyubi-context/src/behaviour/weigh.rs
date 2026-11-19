//! Weighing: the evidence engine's Beta weights take behaviour clues as observations. The
//! answer is a proposal with its reason, or unknown with its reason; never the nearest guess.
use super::{
    clues::{Clue, Findings},
    pattern_pack::Patterns,
};
use crate::{
    mapping_confidence::Confidence,
    mapping_evidence::{BetaWeight, EvidenceWeights},
};
use std::collections::BTreeMap;

/// Where a value starts before behaviour speaks: the tag's confirmed cells, a column and a
/// value, to the value's weight.
pub type Prior<'a> = dyn Fn(&BTreeMap<String, String>, &str, &str) -> BetaWeight + 'a;

/// The engine's own prior: what confirmed machines and the dictionary's rules say about a
/// measure on the tag's machine type; a cold start for everything else.
pub fn prior<'a>(
    weights: &'a EvidenceWeights,
    class_field: &'a str,
    property_field: &'a str,
) -> impl Fn(&BTreeMap<String, String>, &str, &str) -> BetaWeight + 'a {
    move |known, field, value| match known.get(class_field) {
        Some(class) if field == property_field && !class.is_empty() => {
            weights.weight(&class.trim().to_lowercase(), value)
        }
        _ => BetaWeight::COLD_START,
    }
}

/// How often people kept or corrected what each rule proposed: `(kept, corrected)`.
pub type Trust = BTreeMap<String, (u32, u32)>;

/// Why there is no proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unknown {
    /// No rule matched, or no pack is loaded.
    NoClue,
    /// A pack rule says behaviour cannot answer for this tag.
    Stopped,
    /// Clues disagree.
    Conflict,
    /// The clues are too weak.
    Weak,
    /// The readings are outside every normal range.
    OutOfRange,
}

impl Unknown {
    /// Stable code for interfaces; the words come from the pack.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoClue => "no_clue",
            Self::Stopped => "stopped",
            Self::Conflict => "conflict",
            Self::Weak => "weak",
            Self::OutOfRange => "out_of_range",
        }
    }
}

/// The answer for one tag.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Cells proposed, for a person to confirm.
    Proposed {
        /// Proposed cells by column.
        cells: BTreeMap<String, String>,
        /// Proposed name, from the pack's template; may be empty.
        name: String,
        /// Sure or not, as the review already words it.
        confidence: Confidence,
        /// The weakest proposed cell's expected share, 0 to 1.
        share: f64,
    },
    /// No proposal.
    Unknown(Unknown),
}

/// A proposal or an honest unknown, with everything a person needs to judge it.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// The answer.
    pub answer: Answer,
    /// Why, in the pack's words.
    pub why: String,
    /// What a person could do so behaviour can answer; empty when nothing.
    pub ask: String,
    /// Questions for a person; a question never changes a cell.
    pub questions: Vec<String>,
    /// The rules behind the proposed cells, for learning from the person's answer.
    pub rules: Vec<String>,
}

struct Field<'a> {
    /// Candidates, best first.
    ranked: Vec<(&'a str, f64)>,
}

fn fields<'a>(
    findings: &'a Findings,
    known: &BTreeMap<String, String>,
    prior: &Prior<'_>,
    trust: &Trust,
) -> BTreeMap<&'a str, Field<'a>> {
    let mut weights: BTreeMap<(&str, &str), BetaWeight> = BTreeMap::new();
    for clue in &findings.clues {
        let reliability = trust.get(&clue.rule).map_or(1.0, |(kept, corrected)| {
            f64::from(kept + 1) / f64::from(kept + corrected + 1)
        });
        let entry = weights
            .entry((&clue.field, &clue.value))
            .or_insert_with(|| prior(known, &clue.field, &clue.value));
        *entry = entry.observe(clue.yes * reliability, clue.no);
    }
    let mut out: BTreeMap<&str, Field<'_>> = BTreeMap::new();
    for ((field, value), weight) in weights {
        out.entry(field)
            .or_insert(Field { ranked: Vec::new() })
            .ranked
            .push((value, weight.mean()));
    }
    for field in out.values_mut() {
        field
            .ranked
            .sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    }
    out
}

/// The value each column currently leans to, for the makers that compare tags.
pub fn leading(
    patterns: &Patterns,
    findings: &Findings,
    known: &BTreeMap<String, String>,
    prior: &Prior<'_>,
) -> BTreeMap<String, String> {
    let at = patterns.data().thresholds.propose_at;
    fields(findings, known, prior, &Trust::new())
        .into_iter()
        .filter(|(field, _)| !known.contains_key(*field))
        .filter_map(|(field, f)| {
            let (value, share) = f.ranked.first()?;
            (at > 0.0 && *share >= at).then(|| (field.to_owned(), (*value).to_owned()))
        })
        .collect()
}

fn unknown(kind: Unknown, why: String, ask: String, findings: &Findings) -> Proposal {
    Proposal {
        answer: Answer::Unknown(kind),
        why,
        ask,
        questions: findings.questions.clone(),
        rules: Vec::new(),
    }
}

/// Weigh one tag's findings. Cells a person already confirmed (`known`) are never proposed.
pub fn weigh(
    patterns: &Patterns,
    findings: &Findings,
    known: &BTreeMap<String, String>,
    prior: &Prior<'_>,
    trust: &Trust,
) -> Proposal {
    let pack = patterns.data();
    let t = &pack.thresholds;
    if let Some(stop) = findings.stops.first() {
        let kind = if stop.out_of_range {
            Unknown::OutOfRange
        } else {
            Unknown::Stopped
        };
        return unknown(kind, stop.why.clone(), stop.ask.clone(), findings);
    }
    if findings.clues.is_empty() || t.propose_at <= 0.0 {
        return unknown(
            Unknown::NoClue,
            pack.wording.no_clue.clone(),
            String::new(),
            findings,
        );
    }
    let mut cells = BTreeMap::new();
    let mut share = 1.0_f64;
    let mut supporting: Vec<&Clue> = Vec::new();
    for (field, candidates) in fields(findings, known, prior, trust) {
        if known.get(field).is_some_and(|v| !v.is_empty()) {
            continue;
        }
        let Some(&(value, best)) = candidates.ranked.first() else {
            continue;
        };
        if best < t.propose_at {
            continue;
        }
        if let Some(&(other, next)) = candidates.ranked.get(1)
            && next >= t.propose_at
            && best - next < t.conflict_margin
        {
            let why = pack
                .wording
                .conflict
                .replace("{field}", field)
                .replace("{a}", value)
                .replace("{b}", other);
            return unknown(Unknown::Conflict, why, String::new(), findings);
        }
        cells.insert(field.to_owned(), value.to_owned());
        share = share.min(best);
        supporting.extend(
            findings
                .clues
                .iter()
                .filter(|c| c.field == field && c.value == value && c.yes > 0.0),
        );
    }
    if cells.is_empty() {
        return unknown(
            Unknown::Weak,
            pack.wording.weak.clone(),
            String::new(),
            findings,
        );
    }
    let mut why: Vec<&str> = Vec::new();
    let mut rules: Vec<String> = Vec::new();
    for clue in supporting {
        if !clue.why.is_empty() && !why.contains(&clue.why.as_str()) {
            why.push(&clue.why);
        }
        if !clue.rule.is_empty() && !rules.contains(&clue.rule) {
            rules.push(clue.rule.clone());
        }
    }
    let mut name = pack.name.clone();
    while let Some((start, end)) = name
        .find('{')
        .and_then(|s| name[s..].find('}').map(|e| (s, s + e)))
    {
        let column = &name[start + 1..end];
        let value = cells
            .get(column)
            .or_else(|| known.get(column))
            .cloned()
            .unwrap_or_default()
            .replace(['{', '}'], "");
        name.replace_range(start..=end, &value);
    }
    Proposal {
        answer: Answer::Proposed {
            cells,
            name: name.split_whitespace().collect::<Vec<_>>().join(" "),
            confidence: if t.high_at > 0.0 && share >= t.high_at {
                Confidence::High
            } else {
                Confidence::Medium
            },
            share,
        },
        why: why.join(" "),
        ask: String::new(),
        questions: findings.questions.clone(),
        rules,
    }
}
