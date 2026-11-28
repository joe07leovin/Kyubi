//! A machine's kind proposed from its evidence: every kind the packs define is scored from the
//! machine's measures (against each kind's must / can / must-not rules), its names, the site
//! rules a person confirmed and what documents (a drawing, a DEXPI model, the PLC program) say
//! it is. The weights and which evidence outranks which are pack data
//! (`config/kind-proposals.toml`). The best kind and the runner-up come with plain-word reasons
//! and the evidence that won; when nothing decides it, the proposal says what would. Pure and
//! linear in the evidence; one machine at a time.
use crate::mapping_evidence::EvidenceWeights;
use crate::mapping_ontology::Ontology;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// The shipped weights.
const SHIPPED: &str = include_str!("../../../config/kind-proposals.toml");

/// A kind of evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A drawing, a DEXPI model or the PLC program.
    Documents,
    /// A site rule a person confirmed.
    SiteRules,
    /// The machine's measures against each kind's rules.
    Measures,
    /// Its name and its tags' names.
    Names,
}

impl Source {
    /// Its stable code.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Documents => "documents",
            Self::SiteRules => "site_rules",
            Self::Measures => "measures",
            Self::Names => "names",
        }
    }
}

/// The weights and the order of the evidence (pack data).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// The strongest evidence first.
    pub rank: Vec<Source>,
    /// Each kind of evidence's weight.
    pub weights: BTreeMap<Source, f64>,
    /// When a proposal is made.
    pub decide: Decide,
    /// How long a letter code is.
    pub letter_codes: LetterCodes,
}

/// How long a letter code is (the leading letters of a machine's name).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LetterCodes {
    /// Fewest letters.
    pub min: usize,
    /// Most letters.
    pub max: usize,
}

/// When a proposal is made.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decide {
    /// Measures alone decide only with this lead over the runner-up.
    pub margin: f64,
    /// Below this score a kind is not proposed.
    pub min_score: f64,
    /// Reasons per kind, at most.
    pub reasons: usize,
}

impl Policy {
    /// The shipped policy.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, String> {
        Self::parse(SHIPPED)
    }

    /// A policy from a file's text: every kind of evidence ranked once and weighed.
    ///
    /// # Errors
    /// Not a policy, a kind of evidence missing or repeated, or a weight that is not a
    /// positive number.
    pub fn parse(text: &str) -> Result<Self, String> {
        let policy: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        let ranked: BTreeSet<Source> = policy.rank.iter().copied().collect();
        if ranked.len() != policy.rank.len()
            || ranked.len() != policy.weights.len()
            || ranked.iter().any(|s| !policy.weights.contains_key(s))
        {
            return Err("every kind of evidence is ranked once and has a weight".into());
        }
        if policy.weights.values().any(|w| !w.is_finite() || *w <= 0.0)
            || !(0.0..=1.0).contains(&policy.decide.margin)
            || !(0.0..=1.0).contains(&policy.decide.min_score)
            || policy.letter_codes.min == 0
            || policy.letter_codes.min > policy.letter_codes.max
        {
            return Err("weights are positive; margin and min_score are shares".into());
        }
        Ok(policy)
    }

    fn weight(&self, source: Source) -> f64 {
        self.weights.get(&source).copied().unwrap_or(0.0)
    }
}

/// What a document says a machine is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSays {
    /// The document (its file name).
    pub document: String,
    /// What it calls it (`PumpCtrlX`, `CentrifugalPump`).
    pub says: String,
    /// Where it says it (`PUMPS, line 7`).
    pub place: String,
}

/// The two sources of site rules match machine names differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameMatch {
    /// A workbook rule looks anywhere in the machine name.
    Substring,
    /// A generated rule matches the complete code that grouped its confirming machines.
    LeadingCode,
}

/// A site rule a person confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteKindRule {
    /// How to match the stored text.
    pub name_match: NameMatch,
    /// What the name holds (`TA`, `FPR`).
    pub contains: String,
    /// The kind it means here.
    pub kind: String,
    /// Where the rule comes from (who confirmed it, when).
    pub origin: String,
}

/// One machine's evidence.
#[derive(Debug, Clone, Default)]
pub struct MachineEvidence {
    /// Its name.
    pub label: String,
    /// Its tags' names.
    pub tags: Vec<String>,
    /// The measures of its signals.
    pub measures: BTreeSet<String>,
    /// What documents say it is.
    pub documents: Vec<DocumentSays>,
}

/// A kind with its score and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The kind.
    pub kind: String,
    /// Its score, a share in `[0, 1]`.
    pub score: f64,
    /// Why, in plain words, strongest evidence first.
    pub reasons: Vec<String>,
}

/// A machine's proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct KindProposal {
    /// The kind proposed; none when nothing decides it.
    pub best: Option<Scored>,
    /// The next best kind.
    pub runner_up: Option<Scored>,
    /// The evidence that decided it.
    pub won_by: Option<Source>,
    /// What stronger evidence overruled, in plain words.
    pub overruled: Vec<String>,
    /// What would decide it, when nothing does.
    pub would_decide: Option<String>,
}

/// What one kind of evidence says about each kind: its support in `[0, 1]` and the words why.
type Says = BTreeMap<String, (f64, Vec<String>)>;

/// Whether this rule supplies site evidence for the machine name.
pub fn applies(rule: &SiteKindRule, policy: &Policy, name: &str) -> bool {
    if rule.contains.is_empty() {
        return false;
    }
    match rule.name_match {
        NameMatch::LeadingCode => {
            letter_code(policy, name).is_some_and(|code| code.eq_ignore_ascii_case(&rule.contains))
        }
        NameMatch::Substring => name.to_lowercase().contains(&rule.contains.to_lowercase()),
    }
}

/// A machine name's letter code: its leading letters, upper case, when as long as the policy says.
pub fn letter_code(policy: &Policy, name: &str) -> Option<String> {
    let letters: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
    (policy.letter_codes.min..=policy.letter_codes.max)
        .contains(&letters.len())
        .then(|| letters.to_uppercase())
}

/// A site rule Kyubi proposes from confirmed kinds: names starting `contains` are `kind` here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleProposal {
    /// The letter code.
    pub contains: String,
    /// The kind every machine with the code has.
    pub kind: String,
    /// Those machines.
    pub from: Vec<String>,
}

/// Site rules to propose from the machines whose kind is confirmed (name, kind): a letter code
/// every such machine shares one kind for, that the naming standard does not already read as
/// that kind, and that no rule or decision covers (`decided`, upper case).
pub fn rule_proposals(
    ontology: &Ontology,
    policy: &Policy,
    confirmed: &[(String, String)],
    decided: &BTreeSet<String>,
) -> Vec<RuleProposal> {
    let mut by_code: BTreeMap<String, (BTreeSet<&str>, Vec<String>)> = BTreeMap::new();
    for (name, kind) in confirmed {
        if let Some(code) = letter_code(policy, name) {
            let entry = by_code.entry(code).or_default();
            entry.0.insert(kind.as_str());
            entry.1.push(name.clone());
        }
    }
    by_code
        .into_iter()
        .filter(|(code, _)| !decided.contains(code))
        .filter_map(|(code, (kinds, from))| {
            let kind = (kinds.len() == 1).then(|| kinds.into_iter().next())??;
            // The standard already reads the code as that kind (its name or a synonym): no site
            // rule needed.
            let standard = ontology
                .classes()
                .iter()
                .find(|t| t.is_word(&code))
                .map(|t| t.name.as_str());
            (standard != Some(kind)).then(|| RuleProposal {
                contains: code,
                kind: kind.to_owned(),
                from,
            })
        })
        .collect()
}

/// The kind a word names, by name, synonym or letter code; or a type name (`PumpCtrlX`).
fn named(ontology: &Ontology, word: &str) -> Option<String> {
    ontology.suggest_class(None, word)
}

/// Propose a kind for one machine.
pub fn propose(
    ontology: &Ontology,
    weights: &EvidenceWeights,
    rules: &[SiteKindRule],
    policy: &Policy,
    machine: &MachineEvidence,
) -> KindProposal {
    let mut by: BTreeMap<Source, Says> = BTreeMap::new();
    // Documents: what a drawing, a model or the program calls it.
    for d in &machine.documents {
        if let Some(kind) = named(ontology, &d.says) {
            let says = by
                .entry(Source::Documents)
                .or_default()
                .entry(kind)
                .or_default();
            says.0 = 1.0;
            says.1
                .push(format!("{} types it {} ({})", d.document, d.says, d.place));
        }
    }
    // Site rules a person confirmed, on its name.
    for r in rules {
        if applies(r, policy, &machine.label) && ontology.has_class(&r.kind) {
            let says = by
                .entry(Source::SiteRules)
                .or_default()
                .entry(r.kind.clone())
                .or_default();
            says.0 = 1.0;
            says.1.push(format!(
                "site rule \"{} is a {} here\" ({})",
                r.contains, r.kind, r.origin
            ));
        }
    }
    // Measures: every kind ranked against its rules.
    if !machine.measures.is_empty() {
        let ranked = weights.rank_classes(ontology, &machine.measures, &BTreeSet::new());
        let says = by.entry(Source::Measures).or_default();
        for c in ranked {
            let mut why = Vec::new();
            if !c.matched_measures.is_empty() {
                why.push(format!("it has {}", c.matched_measures.join(" and ")));
            }
            if !c.missing_must_have.is_empty() {
                why.push(format!(
                    "it has no {} a {} must have",
                    c.missing_must_have.join(" or "),
                    c.equipment_class
                ));
            }
            says.insert(c.equipment_class, (c.tversky_score, why));
        }
    }
    // Names: the machine's own name first, then its tags'.
    for word in std::iter::once(&machine.label).chain(&machine.tags) {
        if let Some(kind) = named(ontology, word) {
            let says = by
                .entry(Source::Names)
                .or_default()
                .entry(kind.clone())
                .or_default();
            if says.0 == 0.0 {
                says.1.push(format!("its name {word} reads as a {kind}"));
            }
            says.0 = 1.0;
        }
    }
    // Every kind's weighted share of the evidence there is.
    let present: f64 = by.keys().map(|s| policy.weight(*s)).sum();
    let mut total: BTreeMap<&str, f64> = BTreeMap::new();
    for (source, says) in &by {
        for (kind, (support, _)) in says {
            *total.entry(kind.as_str()).or_default() += policy.weight(*source) * support;
        }
    }
    let score = |kind: &str| {
        if present > 0.0 {
            total.get(kind).copied().unwrap_or(0.0) / present
        } else {
            0.0
        }
    };
    let reasons = |kind: &str| -> Vec<String> {
        policy
            .rank
            .iter()
            .filter_map(|s| by.get(s)?.get(kind))
            .flat_map(|(_, why)| why.iter().cloned())
            .take(policy.decide.reasons)
            .collect()
    };
    let scored = |kind: &str| Scored {
        kind: kind.to_owned(),
        score: score(kind),
        reasons: reasons(kind),
    };
    let mut order: Vec<&str> = total.keys().copied().collect();
    order.sort_by(|a, b| score(b).total_cmp(&score(a)).then_with(|| a.cmp(b)));
    // The strongest evidence that names a kind decides it (measures name none on their own).
    // Evidence ranked above the measures decides on its own when it names a kind; the measures
    // and what ranks below them only add up, and lead only by the margin.
    let above: Vec<Source> = policy
        .rank
        .iter()
        .copied()
        .take_while(|s| *s != Source::Measures)
        .collect();
    let deciding = above
        .iter()
        .copied()
        .find(|s| by.get(s).is_some_and(|k| !k.is_empty()));
    let (best, won_by) = match deciding {
        Some(source) => {
            let named_by = &by[&source];
            let kind = order.iter().copied().find(|k| named_by.contains_key(*k));
            (kind, kind.map(|_| source))
        }
        None => {
            let lead = order
                .first()
                .map(|k| score(k) - order.get(1).map_or(0.0, |r| score(r)));
            match (order.first(), lead) {
                (Some(k), Some(lead))
                    if score(k) >= policy.decide.min_score && lead >= policy.decide.margin =>
                {
                    // Won by what gave it the most.
                    let source = by
                        .iter()
                        .filter_map(|(s, says)| {
                            says.get(*k)
                                .map(|(support, _)| (*s, policy.weight(*s) * support))
                        })
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(s, _)| s);
                    (Some(*k), source)
                }
                _ => (None, None),
            }
        }
    };
    let best = best.filter(|k| score(k) > 0.0);
    let runner = order
        .iter()
        .copied()
        .find(|k| Some(*k) != best)
        .filter(|k| score(k) > 0.0);
    // What the proposal goes against, never silently: every source but the measures that names
    // another kind.
    let overruled = match best {
        Some(kind) => policy
            .rank
            .iter()
            .filter(|s| **s != Source::Measures)
            .filter_map(|s| by.get(s))
            .flat_map(|says| says.iter().filter(|(k, _)| k.as_str() != kind))
            .flat_map(|(_, (_, why))| why.iter().cloned())
            .collect(),
        None => Vec::new(),
    };
    // Nothing decides it: between the two leading kinds.
    let would_decide = best.is_none().then(|| {
        would_decide(
            weights,
            ontology,
            machine,
            order.first().copied(),
            order.get(1).copied(),
        )
    });
    KindProposal {
        best: best.map(scored),
        runner_up: runner.map(scored),
        won_by,
        overruled,
        would_decide,
    }
}

/// What would decide between the two leading kinds: a measure one must have and the other need
/// not, that the machine lacks; else a drawing or the PLC program.
fn would_decide(
    weights: &EvidenceWeights,
    ontology: &Ontology,
    machine: &MachineEvidence,
    first: Option<&str>,
    second: Option<&str>,
) -> String {
    let (Some(a), Some(b)) = (first, second) else {
        return "a drawing, the PLC program or one of its signals would decide it".into();
    };
    let must = |kind: &str| -> BTreeSet<String> {
        weights
            .rank_classes(ontology, &BTreeSet::new(), &BTreeSet::new())
            .into_iter()
            .find(|c| c.equipment_class == kind)
            .map(|c| c.missing_must_have.into_iter().collect())
            .unwrap_or_default()
    };
    let (ma, mb) = (must(a), must(b));
    ma.symmetric_difference(&mb)
        .find(|m| !machine.measures.contains(*m))
        .map_or_else(
            || format!("{a} or {b}: a drawing or the PLC program would decide it"),
            |m| format!("{a} or {b}: a {m} signal would decide it"),
        )
}
