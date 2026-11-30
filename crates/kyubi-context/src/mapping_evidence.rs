//! Conjugate Beta-Binomial evidence weights and rule checks for `ONT-001`. Pure: no I/O.
//!
//! Mental model: every `(equipment_class, measure)` edge holds pseudo-counts `alpha` (machines of
//! the class carrying the measure) and `beta` (machines without it). The expected probability that
//! a machine of `class` carries `measure` is `alpha / (alpha + beta)`.
//!
//! Invariants:
//! - [`EvidenceWeights::recompute`] is a pure deterministic function of the ontology and site rows;
//!   weights are derived on demand and never persisted as truth.
//! - Every edge maintains `alpha > 0` and `beta > 0` (`0 < theta < 1`).
//! - Human-curated `ONT-001` rules are never mutated by evidence.

use std::collections::{BTreeMap, BTreeSet};

use crate::mapping_asset::normalise_machine_type;
use crate::mapping_ontology::{Ontology, Term};
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::col;
use crate::mapping_suggest::suggest_segment;

include!(concat!(env!("OUT_DIR"), "/evidence_policy.rs"));

/// Site-owned choices for evidence accumulation and inference.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EvidencePolicy {
    /// Confirmed machines counted at full weight per scope.
    pub site_cap: f64,
    /// Evidence retained per inheritance hop.
    pub shrinkage_gamma: f64,
    /// Minimum similarity before suggesting a machine type.
    pub tversky_min_score: f64,
}
impl Default for EvidencePolicy {
    fn default() -> Self {
        Self {
            site_cap: DEFAULT_SITE_CAP,
            shrinkage_gamma: DEFAULT_SHRINKAGE_GAMMA,
            tversky_min_score: DEFAULT_TVERSKY_MIN_SCORE,
        }
    }
}
impl EvidencePolicy {
    /// Reject non-finite or ineffective choices instead of silently using defaults.
    pub fn validate(&self) -> Result<(), String> {
        if !self.site_cap.is_finite()
            || self.site_cap < 1.0
            || !self.shrinkage_gamma.is_finite()
            || !(MIN_GAMMA..=1.0).contains(&self.shrinkage_gamma)
            || !self.tversky_min_score.is_finite()
            || !(0.0..=1.0).contains(&self.tversky_min_score)
        {
            return Err(
                "Evidence policy requires a positive cap and bounded shrinkage/similarity".into(),
            );
        }
        Ok(())
    }
}

/// Column holding the engineer's answer to an equipment rule warning (an extra workbook cell).
pub const RULE_ANSWER_COLUMN: &str = col::RULE_ANSWER;
/// Column holding the engineer's note on an equipment rule warning (an extra workbook cell).
pub const RULE_NOTE_COLUMN: &str = col::RULE_NOTE;

/// Conjugate Beta pseudo-counts for one (equipment class, measure) edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BetaWeight {
    /// YES count: machines of the class that have the measure.
    pub alpha: f64,
    /// NO count: machines of the class that do not.
    pub beta: f64,
}

impl BetaWeight {
    /// Seed for a measure in `must_have`: 9.5 of 10 virtual machines have it.
    pub const MUST_HAVE: Self = Self::new(9.5, 0.5);
    /// Seed for a measure a listed part must have: 7.5 of 10.
    pub const PART_MUST_HAVE: Self = Self::new(7.5, 2.5);
    /// Seed for a measure in `can_have`: 3 of 10.
    pub const CAN_HAVE: Self = Self::new(3.0, 7.0);
    /// Seed for a measure in `cannot_have`: 0.2 of 10 (rare, never impossible).
    pub const CANNOT_HAVE: Self = Self::new(0.2, 9.8);
    /// Seed for a measure no rule mentions on a class without a parent, and for unknown edges.
    pub const COLD_START: Self = Self::new(0.5, 4.5);

    /// Pseudo-counts `alpha` (YES) and `beta` (NO).
    pub const fn new(alpha: f64, beta: f64) -> Self {
        Self { alpha, beta }
    }

    /// Expected chance that a machine of the class has the measure: `alpha / (alpha + beta)`.
    pub fn mean(self) -> f64 {
        let total = self.effective_samples();
        if total > 0.0 { self.alpha / total } else { 0.5 }
    }

    /// How much evidence the edge rests on: `alpha + beta`.
    pub fn effective_samples(self) -> f64 {
        self.alpha + self.beta
    }

    /// Both counts scaled by `gamma`: the same mean, resting on less evidence.
    #[must_use]
    pub fn shrink(self, gamma: f64) -> Self {
        Self::new(self.alpha * gamma, self.beta * gamma)
    }

    /// The counts with `yes` added to `alpha` and `no` to `beta`.
    #[must_use]
    pub fn observe(self, yes: f64, no: f64) -> Self {
        Self::new(self.alpha + yes, self.beta + no)
    }
}

/// Engineer's resolution for an equipment rule warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleAnswer {
    /// The mapping is incomplete and will be fixed; excluded from evidence.
    FixLater,
    /// Intentional exception; recorded as evidence against the rule.
    CorrectAsIs,
    /// The machine type was misclassified; resolved by correcting the class.
    WrongMachineType,
}

impl RuleAnswer {
    /// All answers, in workbook order.
    pub const ALL: [Self; 3] = [Self::FixLater, Self::CorrectAsIs, Self::WrongMachineType];

    /// The text the workbook shows.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FixLater => "Fix later",
            Self::CorrectAsIs => "Correct as is",
            Self::WrongMachineType => "Wrong machine type",
        }
    }

    /// The answer a cell holds, ignoring case and surrounding space.
    pub fn parse(cell: &str) -> Option<Self> {
        let cell = cell.trim();
        Self::ALL
            .into_iter()
            .find(|answer| answer.as_str().eq_ignore_ascii_case(cell))
    }
}

/// The kind of equipment rule a machine breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EquipmentRuleKind {
    /// A measure the class must have is missing.
    MissingMustHave,
    /// A measure the class must not have is present.
    PresentCannotHave,
}

/// One equipment rule warning, with the engineer's answer if there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquipmentRuleFinding {
    /// The device the machine is on.
    pub device: String,
    /// The machine's equipment name, normalised.
    pub equipment: String,
    /// The machine's class, normalised.
    pub equipment_class: String,
    /// Which rule.
    pub kind: EquipmentRuleKind,
    /// The measure the rule is about.
    pub measure: String,
    /// The class whose definition wrote the rule (the machine's class or an ancestor).
    pub origin_class: String,
    /// The engineer's answer, if any.
    pub answer: Option<RuleAnswer>,
    /// The engineer's note; empty if none.
    pub note: String,
}

impl std::fmt::Display for EquipmentRuleFinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            EquipmentRuleKind::MissingMustHave => write!(
                f,
                "equipment {} ({}) is missing required measure {:?} (rule on {})",
                self.equipment, self.equipment_class, self.measure, self.origin_class
            ),
            EquipmentRuleKind::PresentCannotHave => write!(
                f,
                "equipment {} ({}) has prohibited measure {:?} (rule on {})",
                self.equipment, self.equipment_class, self.measure, self.origin_class
            ),
        }
    }
}

/// Aggregated exception counts supporting an ontology rule refinement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OntologyRuleProposal {
    /// The class the rule is on.
    pub equipment_class: String,
    /// Which rule.
    pub kind: EquipmentRuleKind,
    /// The measure.
    pub measure: String,
    /// Confirmed machines of the class.
    pub total_machines: usize,
    /// Of those, machines answered "Correct as is" for this rule.
    pub excepted_machines: usize,
    /// The engineers' notes, in order.
    pub notes: Vec<String>,
}

/// One site's rows and rule exceptions, the evidence of that site.
#[derive(Debug, Clone, Copy, Default)]
pub struct SiteEvidenceInput<'a> {
    /// The site's name.
    pub site: &'a str,
    /// The site's mapping rows.
    pub rows: &'a [RawMappingRow],
    /// The site's answered rule warnings.
    pub exceptions: &'a [EquipmentRuleFinding],
}

/// A machine type ranked for a set of measures (Tversky set overlap).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassCandidate {
    /// The class.
    pub equipment_class: String,
    /// Score in `[0, 1]`; higher is a better fit.
    pub tversky_score: f64,
    /// Observed measures the class expects.
    pub matched_measures: Vec<String>,
    /// Measures the class expects that were not observed.
    pub missing_must_have: Vec<String>,
}

/// Two machines with similar sensor sets (weighted Jaccard overlap).
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarEquipmentGroup {
    /// The confirmed machine's device.
    pub source_device: String,
    /// The confirmed machine's equipment name.
    pub source_equipment: String,
    /// The open machine's device.
    pub target_device: String,
    /// The open machine's equipment name.
    pub target_equipment: String,
    /// The confirmed machine's class.
    pub equipment_class: String,
    /// Weighted Jaccard score in `[0, 1]`.
    pub jaccard_score: f64,
    /// Measures both machines have.
    pub shared_measures: Vec<String>,
}

/// The weight of every (class, measure) edge: seed priors plus capped site evidence.
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceWeights {
    edges: BTreeMap<(String, String), BetaWeight>,
    site_cap: f64,
    shrinkage_gamma: f64,
}

impl EvidenceWeights {
    /// The seed priors of `ontology` alone, children inheriting `gamma`-scaled parent counts.
    pub fn from_ontology(ontology: &Ontology, gamma: f64) -> Self {
        let gamma = normalised_gamma(gamma);
        let measures: Vec<&str> = ontology
            .properties()
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        let mut edges = BTreeMap::new();
        for class in ontology.classes() {
            for measure in &measures {
                let prior = prior_of(ontology, class, measure, gamma);
                edges.insert((class.name.clone(), (*measure).to_owned()), prior);
            }
        }
        Self {
            edges,
            site_cap: DEFAULT_SITE_CAP,
            shrinkage_gamma: gamma,
        }
    }

    /// Seed priors plus the evidence of every site, each site's machines of one class counted
    /// with weight `min(1, site_cap / machines)`. Pure and deterministic.
    pub fn recompute(
        ontology: &Ontology,
        sites: &[SiteEvidenceInput<'_>],
        site_cap: f64,
        gamma: f64,
    ) -> Self {
        let mut weights = Self::from_ontology(ontology, gamma);
        weights.site_cap = normalised_site_cap(site_cap);
        // (class, measure) -> (weighted yes, weighted no), summed over sites.
        let mut evidence: BTreeMap<(String, String), (f64, f64)> = BTreeMap::new();
        for site in sites {
            let machines = site_machines(site);
            let mut per_class: BTreeMap<&str, usize> = BTreeMap::new();
            for machine in machines.values() {
                *per_class.entry(machine.class.as_str()).or_insert(0) += 1;
            }
            for machine in machines.values() {
                let count = per_class.get(machine.class.as_str()).copied().unwrap_or(1);
                let w = site_weight(weights.site_cap, count);
                for edge in &machine.yes {
                    evidence.entry(edge.clone()).or_insert((0.0, 0.0)).0 += w;
                }
                for edge in machine.no.difference(&machine.yes) {
                    evidence.entry(edge.clone()).or_insert((0.0, 0.0)).1 += w;
                }
            }
        }
        for (edge, (yes, no)) in evidence {
            let prior = weights.weight(&edge.0, &edge.1);
            weights.edges.insert(edge, prior.observe(yes, no));
        }
        weights
    }

    /// The weight of an edge; [`BetaWeight::COLD_START`] for an edge the ontology does not know.
    pub fn weight(&self, class: &str, measure: &str) -> BetaWeight {
        self.edges
            .get(&(class.to_owned(), measure.to_owned()))
            .copied()
            .unwrap_or(BetaWeight::COLD_START)
    }

    /// The expected chance that a machine of `class` has `measure`.
    pub fn theta(&self, class: &str, measure: &str) -> f64 {
        self.weight(class, measure).mean()
    }

    /// Every edge, sorted by class then measure.
    pub fn edges(&self) -> impl Iterator<Item = (&str, &str, BetaWeight)> {
        self.edges
            .iter()
            .map(|((class, measure), w)| (class.as_str(), measure.as_str(), *w))
    }

    /// The per-site cap in use.
    pub fn site_cap(&self) -> f64 {
        self.site_cap
    }

    /// The inheritance shrinkage in use.
    pub fn shrinkage_gamma(&self) -> f64 {
        self.shrinkage_gamma
    }

    /// Tversky similarity score in `[0, 1]` between observed `measures`/`parts` and `class`.
    pub fn tversky_class_score(
        &self,
        ontology: &Ontology,
        class: &str,
        measures: &BTreeSet<String>,
        parts: &BTreeSet<String>,
    ) -> f64 {
        self.candidate(ontology, class, measures, parts)
            .0
            .tversky_score
    }

    /// Ranks all ontology classes for `measures` and `parts` by descending Tversky score, breaking
    /// ties by effective sample size and class name.
    pub fn rank_classes(
        &self,
        ontology: &Ontology,
        measures: &BTreeSet<String>,
        parts: &BTreeSet<String>,
    ) -> Vec<ClassCandidate> {
        #[allow(clippy::cast_possible_truncation)]
        let grid = |x: f64| (x * 1e9).round() as i64;
        let mut ranked: Vec<(i64, i64, ClassCandidate)> = ontology
            .classes()
            .iter()
            .map(|t| {
                let (candidate, evidence) = self.candidate(ontology, &t.name, measures, parts);
                (grid(candidate.tversky_score), grid(evidence), candidate)
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.equipment_class.cmp(&b.2.equipment_class))
        });
        ranked.into_iter().map(|(_, _, c)| c).collect()
    }

    fn candidate(
        &self,
        ontology: &Ontology,
        class: &str,
        measures: &BTreeSet<String>,
        parts: &BTreeSet<String>,
    ) -> (ClassCandidate, f64) {
        let listed_parts: BTreeSet<String> = ontology
            .effective_rules(class)
            .parts
            .into_iter()
            .map(|rule| rule.measure)
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let mut matched = parts.intersection(&listed_parts).count() as f64;
        let mut unexpected = 0.0;
        let mut matched_measures = Vec::new();
        let weights: BTreeMap<_, _> = self
            .edges
            .iter()
            .filter(|((owner, _), _)| owner == class)
            .map(|((_, measure), weight)| (measure.as_str(), *weight))
            .collect();
        let mut evidence = 0.0;
        for measure in measures {
            let weight = weights
                .get(measure.as_str())
                .copied()
                .unwrap_or(BetaWeight::COLD_START);
            evidence += weight.effective_samples();
            let theta = weight.mean();
            matched += theta;
            unexpected += 1.0 - theta;
            if theta >= EXPECTED_SHARE {
                matched_measures.push(measure.clone());
            }
        }
        let mut missing = 0.0;
        let mut missing_must_have = Vec::new();
        for (measure, weight) in weights {
            if measures.contains(measure) {
                continue;
            }
            let theta = weight.mean();
            if theta >= EXPECTED_SHARE {
                missing += theta;
                missing_must_have.push(measure.to_owned());
            }
        }
        let denominator = matched + MISSING_WEIGHT * missing + UNEXPECTED_WEIGHT * unexpected;
        (
            ClassCandidate {
                equipment_class: class.to_owned(),
                tversky_score: if denominator > 0.0 {
                    matched / denominator
                } else {
                    0.0
                },
                matched_measures,
                missing_must_have,
            },
            evidence,
        )
    }

    /// Inverse-class-frequency specificity of `measure` across ontology classes.
    pub fn measure_specificity(&self, measure: &str) -> f64 {
        const COMMON: f64 = COMMON_SHARE;
        let mut classes = BTreeSet::new();
        let mut having = 0_usize;
        let mut strongest: f64 = 0.0;
        for ((class, m), weight) in &self.edges {
            classes.insert(class.as_str());
            if m != measure {
                continue;
            }
            let theta = weight.mean();
            strongest = strongest.max(theta);
            if theta >= COMMON {
                having += 1;
            }
        }
        if classes.is_empty() {
            return 1.0;
        }
        if strongest == 0.0 {
            strongest = BetaWeight::COLD_START.mean();
        }
        #[allow(clippy::cast_precision_loss)]
        let ratio = classes.len() as f64 / having.max(1) as f64;
        strongest * ratio.ln_1p()
    }
}

/// Extracts ontology part classes referenced by name, synonym, or 4+-letter prefix in `words`.
pub fn part_classes_in<S: AsRef<str>>(ontology: &Ontology, words: &[S]) -> BTreeSet<String> {
    let listed: BTreeSet<&str> = ontology
        .classes()
        .iter()
        .flat_map(|t| t.parts.iter().map(String::as_str))
        .collect();
    let mut found = BTreeSet::new();
    for word in words {
        let word = word.as_ref().trim();
        if word.is_empty() {
            continue;
        }
        let hit = ontology.classes().iter().find(|t| {
            if !listed.contains(t.name.as_str()) {
                return false;
            }
            let key = t.word_key(word);
            let name = t.word_key(&t.name);
            !key.is_empty()
                && (name == key
                    || t.synonyms.iter().any(|alias| t.word_key(alias) == key)
                    || (key.chars().count() >= 4 && name.starts_with(key.as_ref())))
        });
        if let Some(term) = hit {
            found.insert(term.name.clone());
        }
    }
    found
}

/// Checks `rows` for missing `must_have` and present `cannot_have` measures per machine.
pub fn check_equipment_rules(
    ontology: &Ontology,
    rows: &[RawMappingRow],
) -> Vec<EquipmentRuleFinding> {
    let mut findings = Vec::new();
    let kind_field = if ontology.bindings.kind.is_empty() {
        col::EQUIPMENT_CLASS
    } else {
        &ontology.bindings.kind
    };
    let measure_field = if ontology.bindings.measure.is_empty() {
        col::SIGNAL_PROPERTY
    } else {
        &ontology.bindings.measure
    };
    let class_of = |row: &RawMappingRow| {
        let value = row.cell(kind_field).trim();
        if ontology.has_class(value) {
            value.to_owned()
        } else {
            normalise_machine_type(value)
        }
    };
    let measure_of = |row: &RawMappingRow| {
        let value = row.cell(measure_field).trim();
        if ontology.has_property(value) {
            value.to_owned()
        } else {
            value.to_lowercase()
        }
    };
    for ((device, equipment), members) in rule_machines(rows) {
        let class = members
            .iter()
            .map(|row| class_of(row))
            .find(|c| !c.is_empty())
            .unwrap_or_default();
        if !ontology.has_class(&class) {
            continue;
        }
        let measures: BTreeSet<String> = members
            .iter()
            .map(|row| measure_of(row))
            .filter(|m| !m.is_empty())
            .collect();
        let answer = members
            .iter()
            .find_map(|r| RuleAnswer::parse(r.cell(RULE_ANSWER_COLUMN)));
        let note = members
            .iter()
            .map(|r| r.cell(RULE_NOTE_COLUMN).trim())
            .find(|n| !n.is_empty())
            .unwrap_or_default()
            .to_owned();
        use kyubi_context_contract::context::{ContextResolver, ExpectationEffect};
        let rules = ontology.expected(&class);
        for rule in rules {
            if rule.condition.as_ref().is_some_and(|condition| {
                !measures.contains(condition)
                    && !members
                        .iter()
                        .any(|row| ontology.is_a(&class_of(row), condition))
            }) {
                continue;
            }
            let matches =
                |row: &RawMappingRow, target: &kyubi_context_contract::context::ExpectedSignal| {
                    if measure_of(row) != target.measure {
                        return false;
                    }
                    if let Some(wanted) = &target.sort {
                        let field = &ontology.bindings.sort;
                        let fields = std::collections::BTreeMap::from([(
                            field.clone(),
                            row.cell(field).to_owned(),
                        )]);
                        let confirmed = if MappingStatus::parse(&row.status)
                            == Some(MappingStatus::Confirmed)
                            && !row.is_guess(field)
                        {
                            std::collections::BTreeSet::from([field.clone()])
                        } else {
                            Default::default()
                        };
                        ontology.point(&fields, &confirmed).sort.value() == Some(wanted)
                    } else {
                        true
                    }
                };
            let count = members
                .iter()
                .filter(|row| rule.alternatives.iter().any(|target| matches(row, target)))
                .count();
            let alternatives = rule
                .alternatives
                .iter()
                .filter(|target| members.iter().any(|row| matches(row, target)))
                .count();
            let present = count != 0;
            let kind = match rule.effect {
                _ if rule.exclusive && alternatives > 1 => EquipmentRuleKind::PresentCannotHave,
                _ if rule.cardinality.is_some_and(|bounds| count < bounds.min) => {
                    EquipmentRuleKind::MissingMustHave
                }
                _ if rule
                    .cardinality
                    .and_then(|bounds| bounds.max)
                    .is_some_and(|max| count > max) =>
                {
                    EquipmentRuleKind::PresentCannotHave
                }
                ExpectationEffect::Required if !present => EquipmentRuleKind::MissingMustHave,
                ExpectationEffect::Forbidden if present => EquipmentRuleKind::PresentCannotHave,
                _ => continue,
            };
            let measure = rule
                .alternatives
                .iter()
                .map(|target| {
                    target.sort.as_ref().map_or_else(
                        || target.measure.clone(),
                        |sort| format!("{} ({sort})", target.measure),
                    )
                })
                .collect::<Vec<_>>()
                .join(" | ");
            findings.push(EquipmentRuleFinding {
                device: device.clone(),
                equipment: equipment.clone(),
                equipment_class: class.clone(),
                kind,
                measure,
                origin_class: rule.kind,
                answer,
                note: note.clone(),
            });
        }
    }
    findings
}

/// Aggregates `CorrectAsIs` exceptions on confirmed machines into ontology rule proposals.
pub fn propose_ontology_rules(
    ontology: &Ontology,
    rows: &[RawMappingRow],
) -> Vec<OntologyRuleProposal> {
    let confirmed_machines: BTreeSet<(String, String)> = rule_machines(rows)
        .into_iter()
        .filter(|(_, members)| {
            members
                .iter()
                .any(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
        })
        .map(|(key, _)| key)
        .collect();
    let mut totals: BTreeMap<String, usize> = BTreeMap::new();
    for ((device, equipment), members) in rule_machines(rows) {
        if !confirmed_machines.contains(&(device, equipment)) {
            continue;
        }
        if let Some(class) = members
            .iter()
            .map(|r| normalise_machine_type(&r.equipment_class))
            .find(|c| !c.is_empty())
        {
            *totals.entry(class).or_insert(0) += 1;
        }
    }
    let mut proposals: BTreeMap<(String, EquipmentRuleKind, String), OntologyRuleProposal> =
        BTreeMap::new();
    for finding in check_equipment_rules(ontology, rows) {
        let key = (finding.device.clone(), finding.equipment.clone());
        if finding.answer != Some(RuleAnswer::CorrectAsIs) || !confirmed_machines.contains(&key) {
            continue;
        }
        let entry = proposals
            .entry((
                finding.equipment_class.clone(),
                finding.kind,
                finding.measure.clone(),
            ))
            .or_insert_with(|| OntologyRuleProposal {
                equipment_class: finding.equipment_class.clone(),
                kind: finding.kind,
                measure: finding.measure.clone(),
                total_machines: totals.get(&finding.equipment_class).copied().unwrap_or(0),
                excepted_machines: 0,
                notes: Vec::new(),
            });
        entry.excepted_machines += 1;
        if !finding.note.is_empty() {
            entry.notes.push(finding.note);
        }
    }
    proposals.into_values().collect()
}

fn normalise_equipment(value: &str) -> String {
    suggest_segment(value.trim()).unwrap_or_else(|| value.trim().to_lowercase())
}

fn rule_machines(rows: &[RawMappingRow]) -> BTreeMap<(String, String), Vec<&RawMappingRow>> {
    let mut machines: BTreeMap<(String, String), Vec<&RawMappingRow>> = BTreeMap::new();
    for row in rows {
        if MappingStatus::parse(&row.status) == Some(MappingStatus::Ignore) {
            continue;
        }
        let equipment = normalise_equipment(&row.equipment);
        if equipment.is_empty() {
            continue;
        }
        machines
            .entry((row.device.clone(), equipment))
            .or_default()
            .push(row);
    }
    machines
}

fn normalised_gamma(gamma: f64) -> f64 {
    if gamma.is_finite() {
        gamma.clamp(MIN_GAMMA, 1.0)
    } else {
        DEFAULT_SHRINKAGE_GAMMA
    }
}

fn normalised_site_cap(cap: f64) -> f64 {
    if cap.is_finite() {
        cap.max(1.0)
    } else {
        DEFAULT_SITE_CAP
    }
}

fn site_weight(cap: f64, machines: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let machines = machines.max(1) as f64;
    (cap / machines).min(1.0)
}

fn prior_of(ontology: &Ontology, class: &Term, measure: &str, gamma: f64) -> BetaWeight {
    let mut scale = 1.0;
    let mut current = class;
    for _ in 0..=ontology.classes().len() {
        if let Some(own) = own_rule(ontology, current, measure) {
            return own.shrink(scale);
        }
        let parent = current
            .parent
            .as_deref()
            .and_then(|p| ontology.classes().iter().find(|t| t.name == p));
        match parent {
            Some(parent) => {
                scale *= gamma;
                current = parent;
            }
            None => break,
        }
    }
    BetaWeight::COLD_START.shrink(scale)
}

fn own_rule(ontology: &Ontology, class: &Term, measure: &str) -> Option<BetaWeight> {
    let listed = |list: &[String]| list.iter().any(|m| m == measure);
    if listed(&class.must_have) {
        return Some(BetaWeight::MUST_HAVE);
    }
    if listed(&class.cannot_have) {
        return Some(BetaWeight::CANNOT_HAVE);
    }
    if listed(&class.can_have) {
        return Some(BetaWeight::CAN_HAVE);
    }
    let part_needs_it = class.parts.iter().any(|part| {
        ontology
            .effective_rules(part)
            .must_have
            .iter()
            .any(|rule| rule.measure == measure)
    });
    part_needs_it.then_some(BetaWeight::PART_MUST_HAVE)
}

#[derive(Debug, Default)]
struct MachineEvidence {
    class: String,
    yes: BTreeSet<(String, String)>,
    no: BTreeSet<(String, String)>,
}

fn site_machines(site: &SiteEvidenceInput<'_>) -> BTreeMap<(String, String), MachineEvidence> {
    let mut machines: BTreeMap<(String, String), MachineEvidence> = BTreeMap::new();
    for row in site.rows {
        if MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed) {
            continue;
        }
        let equipment = normalise_equipment(&row.equipment);
        let class = normalise_machine_type(&row.equipment_class);
        if equipment.is_empty() || class.is_empty() {
            continue;
        }
        let machine = machines.entry((row.device.clone(), equipment)).or_default();
        machine.class.clone_from(&class);
        let measure = row.signal_property.trim().to_lowercase();
        if !measure.is_empty() {
            machine.yes.insert((class.clone(), measure.clone()));
        }
        let guessed_class = guessed_value(row, col::EQUIPMENT_CLASS).map(normalise_machine_type);
        let guessed_measure =
            guessed_value(row, col::SIGNAL_PROPERTY).map(|m| m.trim().to_lowercase());
        if guessed_class.is_none() && guessed_measure.is_none() {
            continue;
        }
        let old_class = guessed_class.unwrap_or_else(|| class.clone());
        let old_measure = guessed_measure.unwrap_or_else(|| measure.clone());
        let corrected =
            (old_class.as_str(), old_measure.as_str()) != (class.as_str(), measure.as_str());
        if corrected && !old_class.is_empty() && !old_measure.is_empty() {
            machine.no.insert((old_class, old_measure));
        }
    }
    for finding in site.exceptions {
        if finding.answer != Some(RuleAnswer::CorrectAsIs) {
            continue;
        }
        let class = normalise_machine_type(&finding.equipment_class);
        if class.is_empty() || finding.measure.is_empty() {
            continue;
        }
        let key = (
            finding.device.clone(),
            normalise_equipment(&finding.equipment),
        );
        let machine = machines.entry(key).or_default();
        machine.class.clone_from(&class);
        let edge = (class, finding.measure.trim().to_lowercase());
        match finding.kind {
            EquipmentRuleKind::MissingMustHave => machine.no.insert(edge),
            EquipmentRuleKind::PresentCannotHave => machine.yes.insert(edge),
        };
    }
    machines
}

fn guessed_value<'r>(row: &'r RawMappingRow, column: &str) -> Option<&'r str> {
    row.guessed
        .split(';')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == column)
        .map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < EPS
    }

    fn ontology() -> Ontology {
        let mut vessel = Term::new("vessel");
        vessel.can_have = vec!["level".into(), "temperature".into(), "pressure".into()];
        let mut tank = Term::new("tank").with_parent("vessel");
        tank.must_have = vec!["level".into()];
        tank.cannot_have = vec!["speed".into()];
        let reactor = {
            let mut t = Term::new("reactor").with_parent("vessel");
            t.must_have = vec!["temperature".into()];
            t.parts = vec!["agitator".into()];
            t
        };
        let batch_reactor = Term::new("batch-reactor").with_parent("reactor");
        let mut agitator = Term::new("agitator").with_synonyms(["ag", "agt"]);
        agitator.must_have = vec!["speed".into()];
        let mut pump = Term::new("pump");
        pump.must_have = vec!["speed".into()];
        pump.can_have = vec!["pressure".into(), "flow".into()];
        Ontology::new(
            vec![vessel, tank, reactor, batch_reactor, agitator, pump],
            ["level", "temperature", "pressure", "speed", "flow"]
                .into_iter()
                .map(Term::new)
                .collect(),
            Vec::new(),
        )
    }

    fn confirmed(device: &str, equipment: &str, class: &str, measure: &str) -> RawMappingRow {
        RawMappingRow {
            device: device.into(),
            equipment: equipment.into(),
            equipment_class: class.into(),
            signal_property: measure.into(),
            status: MappingStatus::Confirmed.as_str().into(),
            ..RawMappingRow::default()
        }
    }

    fn site<'a>(
        rows: &'a [RawMappingRow],
        exceptions: &'a [EquipmentRuleFinding],
    ) -> SiteEvidenceInput<'a> {
        SiteEvidenceInput {
            site: "s",
            rows,
            exceptions,
        }
    }

    #[test]
    fn seed_priors_follow_the_rule_words() {
        let w = EvidenceWeights::from_ontology(&ontology(), DEFAULT_SHRINKAGE_GAMMA);
        assert!(close(w.theta("tank", "level"), 0.95), "must_have");
        assert!(close(w.theta("tank", "speed"), 0.02), "cannot_have");
        assert!(close(w.theta("vessel", "pressure"), 0.30), "can_have");
        assert!(
            close(w.theta("reactor", "speed"), 0.75),
            "a part's must_have"
        );
        assert!(
            close(w.theta("agitator", "flow"), 0.10),
            "unmentioned on a root"
        );
        assert_eq!(w.weight("unknown", "level"), BetaWeight::COLD_START);
    }

    #[test]
    fn hierarchical_shrinkage_keeps_the_mean_and_halves_the_evidence() {
        let w = EvidenceWeights::from_ontology(&ontology(), 0.5);
        let parent = w.weight("vessel", "pressure");
        let child = w.weight("tank", "pressure");
        assert!(close(child.mean(), parent.mean()));
        assert!(close(
            child.effective_samples(),
            0.5 * parent.effective_samples()
        ));
        let grandchild = w.weight("batch-reactor", "temperature");
        assert!(close(grandchild.mean(), 0.95));
        assert!(close(grandchild.effective_samples(), 5.0));
    }

    #[test]
    fn confirmations_add_yes_once_per_machine() {
        let rows = vec![
            confirmed("plc", "TK-201", "tank", "level"),
            confirmed("plc", "TK-201", "tank", "level"),
        ];
        let w = EvidenceWeights::recompute(&ontology(), &[site(&rows, &[])], 50.0, 0.5);
        assert_eq!(w.weight("tank", "level"), BetaWeight::new(10.5, 0.5));
    }

    #[test]
    fn a_correction_moves_weight_from_the_guess_to_the_answer() {
        let mut row = confirmed("plc", "X-201", "reactor", "speed");
        row.guessed = "equipment_class=tank;signal_property=speed".into();
        let w = EvidenceWeights::recompute(&ontology(), &[site(&[row], &[])], 50.0, 0.5);
        assert_eq!(w.weight("reactor", "speed"), BetaWeight::new(8.5, 2.5));
        assert_eq!(w.weight("tank", "speed"), BetaWeight::new(0.2, 10.8));
    }

    #[test]
    fn an_unchanged_guess_is_a_plain_confirmation() {
        let mut row = confirmed("plc", "TK-201", "tank", "level");
        row.guessed = "equipment_class=tank;signal_property=level".into();
        let w = EvidenceWeights::recompute(&ontology(), &[site(&[row], &[])], 50.0, 0.5);
        assert_eq!(w.weight("tank", "level"), BetaWeight::new(10.5, 0.5));
    }

    #[test]
    fn correct_as_is_weakens_the_rule_and_other_answers_do_not() {
        let finding = |answer| EquipmentRuleFinding {
            device: "plc".into(),
            equipment: "tk-9".into(),
            equipment_class: "tank".into(),
            kind: EquipmentRuleKind::MissingMustHave,
            measure: "level".into(),
            origin_class: "tank".into(),
            answer: Some(answer),
            note: String::new(),
        };
        let excepted = [finding(RuleAnswer::CorrectAsIs)];
        let w = EvidenceWeights::recompute(&ontology(), &[site(&[], &excepted)], 50.0, 0.5);
        assert_eq!(w.weight("tank", "level"), BetaWeight::new(9.5, 1.5));
        let later = [finding(RuleAnswer::FixLater)];
        let w = EvidenceWeights::recompute(&ontology(), &[site(&[], &later)], 50.0, 0.5);
        assert_eq!(w.weight("tank", "level"), BetaWeight::MUST_HAVE);
    }

    #[test]
    fn site_capping_and_neutral_no() {
        let mega: Vec<RawMappingRow> = (0..500)
            .map(|n| confirmed("plc", &format!("TK-{n}"), "tank", "level"))
            .collect();
        let w = EvidenceWeights::recompute(&ontology(), &[site(&mega, &[])], 50.0, 0.5);
        assert!(close(w.weight("tank", "level").alpha, 9.5 + 50.0));
        let mut ignored = confirmed("plc", "TK-1", "tank", "level");
        ignored.status = MappingStatus::Ignore.as_str().into();
        let mut suggested = confirmed("plc", "TK-2", "tank", "level");
        suggested.status = MappingStatus::Suggested.as_str().into();
        let w =
            EvidenceWeights::recompute(&ontology(), &[site(&[ignored, suggested], &[])], 50.0, 0.5);
        assert_eq!(w.weight("tank", "level"), BetaWeight::MUST_HAVE);
    }

    #[test]
    fn sites_combine_and_recompute_is_deterministic() {
        let a = vec![confirmed("plc", "TK-1", "tank", "temperature")];
        let b = vec![confirmed("plc", "TK-1", "tank", "temperature")];
        let sites = [site(&a, &[]), site(&b, &[])];
        let first = EvidenceWeights::recompute(&ontology(), &sites, 50.0, 0.5);
        let second = EvidenceWeights::recompute(&ontology(), &sites, 50.0, 0.5);
        assert_eq!(first, second);
        assert_eq!(
            first.weight("tank", "temperature"),
            BetaWeight::new(3.5, 3.5)
        );
    }

    #[test]
    fn every_weight_stays_strictly_between_zero_and_one() {
        let w = EvidenceWeights::from_ontology(&ontology(), 0.0);
        assert!(close(w.shrinkage_gamma(), MIN_GAMMA));
        for (_, _, weight) in w.edges() {
            let theta = weight.mean();
            assert!(theta > 0.0 && theta < 1.0, "{weight:?}");
        }
    }

    #[test]
    fn rule_answers_round_trip() {
        for answer in RuleAnswer::ALL {
            assert_eq!(RuleAnswer::parse(answer.as_str()), Some(answer));
        }
        assert_eq!(
            RuleAnswer::parse("  correct AS is "),
            Some(RuleAnswer::CorrectAsIs)
        );
        assert_eq!(RuleAnswer::parse("maybe"), None);
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn detects_missing_must_have_and_present_cannot_have() {
        let mut rows = vec![
            confirmed("plc", "TK-201", "tank", "temperature"),
            confirmed("plc", "TK-202", "tank", "level"),
            confirmed("plc", "TK-202", "tank", "speed"),
        ];
        let mut ignored = confirmed("plc", "TK-203", "tank", "temperature");
        ignored.status = MappingStatus::Ignore.as_str().into();
        rows.push(ignored);
        let found = check_equipment_rules(&ontology(), &rows);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            (
                found[0].equipment.as_str(),
                found[0].kind,
                found[0].measure.as_str()
            ),
            ("tk-201", EquipmentRuleKind::MissingMustHave, "level")
        );
        assert_eq!(found[0].origin_class, "tank");
        assert_eq!(
            (
                found[1].equipment.as_str(),
                found[1].kind,
                found[1].measure.as_str()
            ),
            ("tk-202", EquipmentRuleKind::PresentCannotHave, "speed")
        );
        let rows = [confirmed("plc", "BR-1", "batch-reactor", "level")];
        let found = check_equipment_rules(&ontology(), &rows);
        assert_eq!(found[0].measure, "temperature");
        assert_eq!(found[0].origin_class, "reactor");
    }

    #[test]
    fn detects_present_cannot_have() {
        let rows = [
            confirmed("plc", "TK-202", "tank", "level"),
            confirmed("plc", "TK-202", "tank", "speed"),
        ];
        let found = check_equipment_rules(&ontology(), &rows);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, EquipmentRuleKind::PresentCannotHave);
        assert_eq!(found[0].measure, "speed");
        assert_eq!(found[0].origin_class, "tank");
    }

    #[test]
    fn aggregates_rule_proposals_from_correct_as_is() {
        let mut rows = Vec::new();
        for n in 0..4 {
            let mut row = confirmed("plc", &format!("TK-{n}"), "tank", "temperature");
            if n < 3 {
                row.set_cell(RULE_ANSWER_COLUMN, "Correct as is".into());
                row.set_cell(RULE_NOTE_COLUMN, format!("radar gone {n}"));
            }
            rows.push(row);
        }
        rows.push(confirmed("plc", "TK-9", "tank", "level"));
        let proposals = propose_ontology_rules(&ontology(), &rows);
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        let p = &proposals[0];
        assert_eq!(
            (p.equipment_class.as_str(), p.measure.as_str()),
            ("tank", "level")
        );
        assert_eq!((p.total_machines, p.excepted_machines), (5, 3));
        assert_eq!(p.notes.len(), 3);
    }

    #[test]
    fn tversky_classifies_x201_as_reactor_and_m305_as_pump() {
        let o = ontology();
        let w = EvidenceWeights::from_ontology(&o, DEFAULT_SHRINKAGE_GAMMA);
        let x201 = w.rank_classes(
            &o,
            &set(&["level", "temperature", "speed"]),
            &set(&["agitator"]),
        );
        assert_eq!(x201[0].equipment_class, "reactor", "{x201:?}");
        assert!(x201[0].tversky_score >= DEFAULT_TVERSKY_MIN_SCORE);
        let tank = x201.iter().find(|c| c.equipment_class == "tank");
        assert!(tank.is_some_and(|t| t.tversky_score < x201[0].tversky_score));
        let m305 = w.rank_classes(&o, &set(&["pressure", "speed"]), &BTreeSet::new());
        assert_eq!(m305[0].equipment_class, "pump", "{m305:?}");
        assert!(m305[0].tversky_score >= DEFAULT_TVERSKY_MIN_SCORE);
        let cold = w.tversky_class_score(&o, "vessel", &set(&["speed", "flow"]), &BTreeSet::new());
        assert!(cold < DEFAULT_TVERSKY_MIN_SCORE, "{cold}");
    }

    #[test]
    fn part_evidence_uses_the_terms_language_profile() {
        let mut o = ontology();
        let term = o.classes.iter_mut().find(|t| t.name == "agitator").unwrap();
        term.synonyms.push("RUEHR WERK".into());
        term.word_fold = Some(std::sync::Arc::new(
            crate::Fold::new(
                true,
                vec![],
                vec![("ü".into(), "ue".into())],
                vec!["_".into()],
            )
            .prepared()
            .unwrap(),
        ));
        assert_eq!(part_classes_in(&o, &["Ｒühr_Werk"]), set(&["agitator"]));
    }

    #[test]
    fn part_words_are_found_only_for_listed_parts() {
        let o = ontology();
        assert_eq!(part_classes_in(&o, &["AGIT", "jkt"]), set(&["agitator"]));
        assert_eq!(part_classes_in(&o, &["agt"]), set(&["agitator"]));
        assert!(
            part_classes_in(&o, &["pump", "tank"]).is_empty(),
            "not listed as parts"
        );
    }

    #[test]
    fn a_measure_few_classes_have_is_more_specific() {
        let w = EvidenceWeights::from_ontology(&ontology(), DEFAULT_SHRINKAGE_GAMMA);
        assert!(close(w.measure_specificity("flow"), 0.3 * 7.0_f64.ln()));
        assert!(close(w.measure_specificity("level"), 0.95 * 2.5_f64.ln()));
    }
}
