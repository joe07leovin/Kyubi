//! The context hub: the one writer of the model's placements, types, units and relations.
//! Producers (the syntax engine's naming pattern, the maths profiler, the document engine,
//! learning) only submit [`Evidence`]; a person's confirmation is evidence that always wins.
//! For each subject and claim the hub keeps each source's latest claim, folds them into one
//! [`Decision`] with its why (sealed when it changes), and marks a close call a conflict for a
//! person. Folding one piece of evidence costs a fixed number of steps (one per source), so a
//! site's work grows with what is submitted, never with what is held. The decisions are rebuilt
//! the same from the sealed evidence ([`Hub::replay`]).
pub mod settings;

use kyubi_context_contract::evidence::{ClaimKind, Decision, Evidence, Source, Standing, Subject};
use kyubi_core::Record;
pub use settings::{Refused, Settings};
use std::collections::{BTreeMap, BTreeSet};

fn slot(source: Source) -> usize {
    Source::ALL.iter().position(|s| *s == source).unwrap_or(0)
}

#[derive(Debug, Clone, Default)]
struct Claim {
    by_source: [Option<Evidence>; Source::ALL.len()],
    decision: Option<Decision>,
}

/// One claim of a subject as the hub holds it: its decision and the evidence behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct Why {
    /// Which claim.
    pub claim: ClaimKind,
    /// The hub's decision.
    pub decision: Decision,
    /// Each source's latest evidence, in source order.
    pub evidence: Vec<Evidence>,
}

/// The hub.
#[derive(Debug, Clone)]
pub struct Hub {
    settings: Settings,
    subjects: BTreeMap<Subject, BTreeMap<ClaimKind, Claim>>,
    conflicts: BTreeSet<(Subject, ClaimKind)>,
    work: u64,
}

impl Hub {
    /// An empty hub.
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            subjects: BTreeMap::new(),
            conflicts: BTreeSet::new(),
            work: 0,
        }
    }

    /// The hub rebuilt from sealed records: every `ContextEvidence` in order (other kinds are
    /// skipped; decisions are derived again, never read back).
    ///
    /// # Errors
    /// A sealed record cannot be opened.
    pub fn replay<'a>(
        settings: Settings,
        records: impl IntoIterator<Item = &'a Record>,
    ) -> Result<Self, Refused> {
        let mut hub = Self::new(settings);
        for record in records {
            if let Some(evidence) = record.open::<Evidence>() {
                let evidence = evidence
                    .map_err(|e| Refused(format!("sealed evidence cannot be read: {e}")))?;
                // Sealed evidence was checked when it was sealed; one the settings now refuse is skipped, said.
                let _ = hub.submit(evidence);
            }
        }
        Ok(hub)
    }

    /// Fold one piece of evidence. Returns the records to seal: the evidence, and the decision
    /// when it changed. The same claim again from the same source changes nothing (no record).
    ///
    /// # Errors
    /// The evidence is refused (bounds, weight, text, the hub is full).
    pub fn submit(&mut self, evidence: Evidence) -> Result<Vec<Record>, Refused> {
        evidence
            .check_within(self.settings.bounds)
            .map_err(Refused)?;
        if !self.subjects.contains_key(&evidence.subject)
            && self.subjects.len() >= self.settings.subjects
        {
            return Err(Refused(format!(
                "the hub holds {} subjects, its limit",
                self.settings.subjects
            )));
        }
        self.work += 1;
        let record = Record::of(&evidence).map_err(|e| Refused(e.to_string()))?;
        let subject = evidence.subject.clone();
        let claim_kind = evidence.claim;
        let claims = self.subjects.entry(subject.clone()).or_default();
        let claim = claims.entry(claim_kind).or_default();
        let at = slot(evidence.source);
        if claim.by_source[at].as_ref().is_some_and(|held| {
            held.value == evidence.value
                && held.weight.to_bits() == evidence.weight.to_bits()
                && held.reasons == evidence.reasons
                && held.by == evidence.by
        }) {
            return Ok(Vec::new());
        }
        claim.by_source[at] = Some(evidence);
        self.work += Source::ALL.len() as u64;
        let decision = decide(&self.settings, &subject, claim_kind, &claim.by_source);
        let mut out = vec![record];
        let changed = claim.decision.as_ref() != decision.as_ref();
        claim.decision.clone_from(&decision);
        let key = (subject, claim_kind);
        match decision {
            Some(d) if changed => {
                if d.standing == Standing::Conflict {
                    self.conflicts.insert(key);
                } else {
                    self.conflicts.remove(&key);
                }
                out.push(Record::of(&d).map_err(|e| Refused(e.to_string()))?);
            }
            _ => {}
        }
        Ok(out)
    }

    /// Everything the hub holds about `subject`, claim by claim.
    pub fn why(&self, subject: &Subject) -> Vec<Why> {
        self.subjects
            .get(subject)
            .map(|claims| {
                claims
                    .iter()
                    .filter_map(|(kind, claim)| {
                        Some(Why {
                            claim: *kind,
                            decision: claim.decision.clone()?,
                            evidence: claim.by_source.iter().flatten().cloned().collect(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Up to `limit` conflicts after `after` (in subject order): close calls for a person.
    pub fn conflicts(
        &self,
        after: Option<&(Subject, ClaimKind)>,
        limit: usize,
    ) -> (Vec<Decision>, usize) {
        let from = match after {
            Some(key) => self.conflicts.range((
                std::ops::Bound::Excluded(key.clone()),
                std::ops::Bound::Unbounded,
            )),
            None => self.conflicts.range(..),
        };
        let page = from
            .take(limit)
            .filter_map(|(s, k)| self.subjects.get(s)?.get(k)?.decision.clone())
            .collect();
        (page, self.conflicts.len())
    }

    /// Every decision, in subject and claim order.
    pub fn decisions(&self) -> impl Iterator<Item = &Decision> {
        self.subjects
            .values()
            .flat_map(|c| c.values().filter_map(|claim| claim.decision.as_ref()))
    }

    /// Subjects held.
    pub fn len(&self) -> usize {
        self.subjects.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.subjects.is_empty()
    }

    /// Steps folding has taken: one per submission and one per source weighed.
    pub fn work(&self) -> u64 {
        self.work
    }
}

/// Numbers in a why: as written, without trailing zeros.
fn number(n: f64) -> String {
    let text = format!("{n:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn bounded(mut why: String, most: usize) -> String {
    if why.len() > most {
        let mut cut = most;
        while !why.is_char_boundary(cut) {
            cut -= 1;
        }
        why.truncate(cut);
        why.push('…');
    }
    why
}

fn decide(
    settings: &Settings,
    subject: &Subject,
    claim: ClaimKind,
    by_source: &[Option<Evidence>; Source::ALL.len()],
) -> Option<Decision> {
    if let Some(person) = &by_source[slot(Source::Person)] {
        return Some(Decision {
            subject: subject.clone(),
            claim,
            value: person.value.clone(),
            standing: Standing::Confirmed,
            why: bounded(
                format!("confirmed by {}", person.by.as_deref().unwrap_or_default()),
                settings.why_bytes,
            ),
        });
    }
    let mut scores: BTreeMap<&str, (f64, Vec<String>)> = BTreeMap::new();
    for evidence in by_source.iter().flatten() {
        let counted = evidence.weight * settings.weight(evidence.source);
        let entry = scores.entry(evidence.value.as_str()).or_default();
        entry.0 += counted;
        entry
            .1
            .push(format!("{} {}", evidence.source.name(), number(counted)));
    }
    let mut ranked: Vec<(&str, (f64, Vec<String>))> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then_with(|| a.0.cmp(b.0)));
    let (value, (top, said)) = ranked.first()?.clone();
    let runner = ranked.get(1);
    let conflict =
        runner.is_some_and(|(_, (score, _))| top > 0.0 && *score >= settings.conflict_ratio * top);
    let mut why = format!("{value} ({})", said.join(", "));
    if let Some((other, (_, also))) = runner {
        why.push_str(&format!("; also {other} ({})", also.join(", ")));
    }
    Some(Decision {
        subject: subject.clone(),
        claim,
        value: value.to_owned(),
        standing: if conflict {
            Standing::Conflict
        } else {
            Standing::Decided
        },
        why: bounded(why, settings.why_bytes),
    })
}
