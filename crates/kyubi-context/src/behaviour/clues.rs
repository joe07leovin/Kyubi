//! Clue makers: pack rules over a read side's numbers. Shape clues look at one tag; event,
//! group and unit clues compare tags, and only inside one candidate group, never all against all.
use super::{
    Observed, Onset, Subject,
    pattern_pack::{Patterns, Support},
    unit_pack::Units,
    weigh::{self, Prior},
};
use std::collections::BTreeMap;

/// Which maker produced a clue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClueKind {
    /// The values of one tag.
    Shape,
    /// The order in which tags reacted.
    Event,
    /// A confirmed tag it moves with.
    Group,
    /// A steady ratio to a related tag.
    Unit,
}

/// One piece of evidence for or against one cell value.
#[derive(Debug, Clone, PartialEq)]
pub struct Clue {
    /// The maker.
    pub kind: ClueKind,
    /// The pack rule that fired.
    pub rule: String,
    /// Schema column.
    pub field: String,
    /// The value spoken for or against.
    pub value: String,
    /// Weight for.
    pub yes: f64,
    /// Weight against.
    pub no: f64,
    /// The reason a person reads.
    pub why: String,
}

/// Why behaviour cannot answer for a tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    /// The pack rule, or empty for a built-in mechanism.
    pub rule: String,
    /// The readings are outside every normal range, rather than a rule saying stop.
    pub out_of_range: bool,
    /// The reason a person reads.
    pub why: String,
    /// What a person could do so behaviour can answer.
    pub ask: String,
}

/// Everything the makers found for one tag.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Findings {
    /// Evidence for and against values.
    pub clues: Vec<Clue>,
    /// Reasons behaviour cannot answer; the first is shown.
    pub stops: Vec<Stop>,
    /// Questions for a person; a question never changes a cell.
    pub questions: Vec<String>,
}

fn clue(kind: ClueKind, rule: &str, why: &str, s: &Support) -> Clue {
    Clue {
        kind,
        rule: rule.to_owned(),
        field: s.field.clone(),
        value: s.value.clone(),
        yes: s.yes,
        no: s.no,
        why: why.to_owned(),
    }
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    let scale = a.abs().max(b.abs());
    scale == 0.0 || (a - b).abs() <= tolerance * scale
}

/// Share of the shifts of the busier tag that the other tag shares within `window` ms.
fn together(a: &[Onset], b: &[Onset], window: i64) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a
        .iter()
        .filter(|x| {
            b.iter()
                .any(|y| x.at_ms.saturating_sub(y.at_ms).saturating_abs() <= window)
        })
        .count();
    shared as f64 / a.len().max(b.len()) as f64
}

fn shape_clues(patterns: &Patterns, observed: &Observed, out: &mut Findings) {
    let pack = patterns.data();
    for shape in &pack.shapes {
        if !Patterns::holds(&shape.when, observed) {
            continue;
        }
        if shape.stops {
            out.stops.push(Stop {
                rule: shape.id.clone(),
                out_of_range: false,
                why: shape.why.clone(),
                ask: shape.ask.clone(),
            });
        }
        out.clues.extend(
            shape
                .supports
                .iter()
                .map(|s| clue(ClueKind::Shape, &shape.id, &shape.why, s)),
        );
    }
    let (Some(low), Some(high)) = (observed.number(&pack.low), observed.number(&pack.high)) else {
        return;
    };
    let inside = |r: &super::pattern_pack::Range| low >= r.min && high <= r.max;
    if !pack.ranges.is_empty() && !pack.ranges.iter().any(inside) {
        out.stops.push(Stop {
            rule: String::new(),
            out_of_range: true,
            why: pack.wording.out_of_range.clone(),
            ask: String::new(),
        });
    }
    // A value keeps its weight when any of its ranges holds the readings.
    let mut judged: BTreeMap<(&str, &str), bool> = BTreeMap::new();
    for range in &pack.ranges {
        *judged.entry((&range.field, &range.value)).or_default() |= inside(range);
    }
    for ((field, value), fits) in judged {
        if !fits && pack.thresholds.out_of_range_no > 0.0 {
            out.clues.push(Clue {
                kind: ClueKind::Shape,
                rule: String::new(),
                field: field.to_owned(),
                value: value.to_owned(),
                yes: 0.0,
                no: pack.thresholds.out_of_range_no,
                why: String::new(),
            });
        }
    }
}

/// The value a tag stands for in `field` when comparing tags: confirmed, else leading.
fn standing<'a>(
    subject: &'a Subject,
    leading: &'a BTreeMap<String, String>,
    field: &str,
) -> Option<&'a str> {
    subject
        .known
        .get(field)
        .filter(|v| !v.is_empty())
        .or_else(|| leading.get(field))
        .map(String::as_str)
}

fn group_clues(
    patterns: &Patterns,
    units: &Units,
    subjects: &[Subject],
    members: &[usize],
    leading: &[BTreeMap<String, String>],
    out: &mut [Findings],
) {
    let pack = patterns.data();
    let t = &pack.thresholds;
    let seen = |i: usize| subjects[i].observed.as_ref();
    for (at, &a) in members.iter().enumerate() {
        for &b in &members[at + 1..] {
            let (Some(oa), Some(ob)) = (seen(a), seen(b)) else {
                continue;
            };
            if t.moves_with <= 0.0 || together(&oa.onsets, &ob.onsets, t.together_ms) < t.moves_with
            {
                continue;
            }
            for (me, other) in [(a, b), (b, a)] {
                for rule in &pack.groups {
                    for column in &rule.inherits {
                        let Some(value) = subjects[other].known.get(column) else {
                            continue;
                        };
                        if value.is_empty() || subjects[me].known.contains_key(column) {
                            continue;
                        }
                        out[me].clues.push(Clue {
                            kind: ClueKind::Group,
                            rule: rule.id.clone(),
                            field: column.clone(),
                            value: value.clone(),
                            yes: rule.yes,
                            no: 0.0,
                            why: rule.why.replace("{other}", &subjects[other].id),
                        });
                    }
                }
            }
            let same = !pack.compare.is_empty()
                && pack.compare.iter().all(|n| {
                    matches!((oa.number(n), ob.number(n)), (Some(x), Some(y)) if close(x, y, t.tolerance))
                });
            if same {
                for (me, other) in [(a, b), (b, a)] {
                    out[me].stops.push(Stop {
                        rule: String::new(),
                        out_of_range: false,
                        why: pack
                            .wording
                            .identical
                            .replace("{other}", &subjects[other].id),
                        ask: String::new(),
                    });
                }
                continue;
            }
            let (Some(sa), Some(sb)) = (oa.number(&pack.spread), ob.number(&pack.spread)) else {
                continue;
            };
            let measure = standing(&subjects[a], &leading[a], &pack.unit_field)
                .or_else(|| standing(&subjects[b], &leading[b], &pack.unit_field));
            let Some(measure) = measure else { continue };
            if sb <= 0.0 || sa <= 0.0 {
                continue;
            }
            if let Some((ua, ub)) = units.explain(measure, sa / sb, t.tolerance) {
                for (me, other, mine, theirs) in [(a, b, ua, ub), (b, a, ub, ua)] {
                    out[me].questions.push(
                        pack.wording
                            .unit_question
                            .replace("{other}", &subjects[other].id)
                            .replace("{unit}", &mine.code)
                            .replace("{other_unit}", &theirs.code),
                    );
                }
            }
        }
    }
    for event in &pack.events {
        let fits = |i: usize, at: usize| {
            let step = &event.steps[at];
            standing(&subjects[i], &leading[i], &step.field) == Some(step.value.as_str())
        };
        // Earliest complete chain: each step is a different tag shifting in time after the last.
        let mut found: Option<Vec<usize>> = None;
        'starts: for &first in members.iter().filter(|&&i| fits(i, 0)) {
            for start in seen(first).map(|o| o.onsets.as_slice()).unwrap_or_default() {
                let mut chain = vec![first];
                let mut last = start.at_ms;
                for (at, step) in event.steps.iter().enumerate().skip(1) {
                    let next = members
                        .iter()
                        .filter(|&&i| !chain.contains(&i) && fits(i, at))
                        .filter_map(|&i| {
                            seen(i)?
                                .onsets
                                .iter()
                                .map(|o| o.at_ms)
                                .filter(|t| *t >= last && t.saturating_sub(last) <= step.within_ms)
                                .min()
                                .map(|t| (t, i))
                        })
                        .min();
                    let Some((when, who)) = next else { break };
                    chain.push(who);
                    last = when;
                }
                if chain.len() == event.steps.len() {
                    found = Some(chain);
                    break 'starts;
                }
            }
        }
        let Some(chain) = found else { continue };
        let order = chain
            .iter()
            .map(|&i| subjects[i].id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let why = event.why.replace("{order}", &order);
        for (at, &who) in chain.iter().enumerate() {
            let step = &event.steps[at];
            out[who].clues.push(Clue {
                kind: ClueKind::Event,
                rule: event.id.clone(),
                field: step.field.clone(),
                value: step.value.clone(),
                yes: event.step_yes,
                no: 0.0,
                why: why.clone(),
            });
            out[who].clues.extend(
                event
                    .supports
                    .iter()
                    .filter(|s| !subjects[who].known.contains_key(&s.field))
                    .map(|s| clue(ClueKind::Event, &event.id, &why, s)),
            );
        }
    }
}

/// Run every maker over the tags. The result is aligned with `subjects`.
pub fn make(
    patterns: &Patterns,
    units: &Units,
    subjects: &[Subject],
    prior: &Prior<'_>,
) -> Vec<Findings> {
    let mut out = vec![Findings::default(); subjects.len()];
    for (subject, findings) in subjects.iter().zip(&mut out) {
        if let Some(observed) = &subject.observed {
            shape_clues(patterns, observed, findings);
        }
    }
    let leading: Vec<_> = subjects
        .iter()
        .zip(&out)
        .map(|(s, f)| weigh::leading(patterns, f, &s.known, prior))
        .collect();
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, subject) in subjects.iter().enumerate() {
        if !subject.group.is_empty() && subject.observed.is_some() {
            groups.entry(&subject.group).or_default().push(i);
        }
    }
    let largest = patterns.data().thresholds.group_max;
    for members in groups.values() {
        if members.len() > 1 && members.len() <= largest {
            group_clues(patterns, units, subjects, members, &leading, &mut out);
        }
    }
    out
}
