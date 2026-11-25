//! The knowledge graph checked against the ontology: every confirmed machine's parts, measures
//! and relations against the rules its kind (and every kind it is a kind of) declares. Pure and
//! bounded; [`Conformance`] keeps each node's result keyed by what it depends on, so a check after
//! a change looks again only at the nodes whose kind, parts, measures or relations changed.
use crate::mapping_ontology::{KindEffect, Ontology};
use kyubi_context_contract::context::{ContextResolver as _, ExpectationEffect};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// One node of the knowledge graph as the check reads it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Node {
    /// Its identity.
    pub id: String,
    /// Its kind, when confirmed.
    pub kind: Option<String>,
    /// The node that holds it.
    pub parent: Option<String>,
    /// The measures of its own signals.
    pub measures: BTreeSet<String>,
}

/// One confirmed relation between two nodes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link {
    /// From.
    pub from: String,
    /// The schema pack's relation id.
    pub relation: String,
    /// To.
    pub to: String,
}

/// What a node breaks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Breach {
    /// A part it must not have (the other node is that part).
    ForbiddenPart,
    /// A part it must have and does not (the kind it lacks).
    MissingPart,
    /// A measure it must have and has no signal of.
    MissingMeasure,
    /// A measure it must not have.
    ForbiddenMeasure,
    /// A relation it must not have to that kind (the other node is its end).
    RelationForbidden,
    /// A relation the packs allow only between other kinds (the other node is its end).
    RelationNotAllowed,
    /// A relation it must have and does not.
    MissingRelation,
}

/// One rule a node breaks, in words, with where the rule comes from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Violation {
    /// The node that breaks it.
    pub node: String,
    /// How.
    pub breach: Breach,
    /// The other node involved (the forbidden part, the relation's end), if any.
    pub other: Option<String>,
    /// What is missing or forbidden: the part's kind, the measure, the relation.
    pub what: String,
    /// The rule's own words.
    pub rule: String,
    /// The pack the rule comes from.
    pub source: String,
    /// The rule is a draft: a warning, not a violation.
    pub draft: bool,
}

/// The ancestors of each kind (itself first), computed once per check.
struct Kinds<'a> {
    ontology: &'a Ontology,
    up: HashMap<String, Vec<String>>,
}

impl Kinds<'_> {
    fn ancestors(&mut self, kind: &str) -> &[String] {
        if !self.up.contains_key(kind) {
            let mut chain = Vec::new();
            let mut at = Some(kind.to_owned());
            while let Some(k) = at.take() {
                if chain.contains(&k) || chain.len() > self.ontology.classes().len() {
                    break;
                }
                at = self
                    .ontology
                    .classes()
                    .iter()
                    .find(|t| t.name == k)
                    .and_then(|t| t.parent.clone());
                chain.push(k);
            }
            self.up.insert(kind.to_owned(), chain);
        }
        &self.up[kind]
    }
    fn is_a(&mut self, kind: &str, ancestor: &str) -> bool {
        self.ancestors(kind).iter().any(|k| k == ancestor)
    }
}

/// A relation out of a node: the relation, its end, and the end's kind.
type Out = (String, String, Option<String>);

/// What one node's result depends on: its kind, its parts' kinds, its measures, its relations
/// out (with their ends' kinds) and its relations in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Inputs {
    kind: Option<String>,
    parts: Vec<(String, Option<String>)>,
    measures: BTreeSet<String>,
    out: Vec<Out>,
}

/// The check, keeping each node's last result by its inputs.
#[derive(Default)]
pub struct Conformance {
    held: HashMap<String, (Inputs, Vec<Violation>)>,
    /// Nodes looked at again by the last check.
    pub checked: usize,
}

impl Conformance {
    /// Every rule the graph breaks, in node order; only nodes whose inputs changed since the
    /// last check are looked at again. `limit` bounds the answer (the count is exact).
    pub fn check(
        &mut self,
        ontology: &Ontology,
        nodes: &[Node],
        links: &[Link],
        limit: usize,
    ) -> (Vec<Violation>, usize) {
        let kind_of: HashMap<&str, Option<&str>> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.kind.as_deref()))
            .collect();
        let mut parts: HashMap<&str, Vec<(String, Option<String>)>> = HashMap::new();
        for n in nodes {
            if let Some(parent) = &n.parent {
                parts
                    .entry(parent.as_str())
                    .or_default()
                    .push((n.id.clone(), n.kind.clone()));
            }
        }
        let mut out: HashMap<&str, Vec<Out>> = HashMap::new();
        for l in links {
            out.entry(l.from.as_str()).or_default().push((
                l.relation.clone(),
                l.to.clone(),
                kind_of
                    .get(l.to.as_str())
                    .copied()
                    .flatten()
                    .map(str::to_owned),
            ));
        }
        let mut kinds = Kinds {
            ontology,
            up: HashMap::new(),
        };
        let allowed_relations: BTreeSet<&str> = ontology
            .relation_rules()
            .iter()
            .filter(|r| r.effect != KindEffect::MustNot)
            .map(|r| r.relation.as_str())
            .collect();
        let mut seen = BTreeSet::new();
        self.checked = 0;
        let mut all = Vec::new();
        for n in nodes {
            seen.insert(n.id.clone());
            let mut inputs = Inputs {
                kind: n.kind.clone(),
                parts: parts.remove(n.id.as_str()).unwrap_or_default(),
                measures: n.measures.clone(),
                out: out.remove(n.id.as_str()).unwrap_or_default(),
            };
            inputs.parts.sort();
            inputs.out.sort();
            let fresh = match self.held.get(&n.id) {
                Some((was, result)) if *was == inputs => result.clone(),
                _ => {
                    self.checked += 1;
                    let result = node(&mut kinds, &allowed_relations, &n.id, &inputs);
                    self.held.insert(n.id.clone(), (inputs, result.clone()));
                    result
                }
            };
            all.extend(fresh);
        }
        self.held.retain(|id, _| seen.contains(id));
        let total = all.len();
        all.truncate(limit);
        (all, total)
    }
}

fn node(
    kinds: &mut Kinds<'_>,
    allowed_relations: &BTreeSet<&str>,
    id: &str,
    inputs: &Inputs,
) -> Vec<Violation> {
    let Some(kind) = inputs.kind.as_deref() else {
        return Vec::new();
    };
    let ontology = kinds.ontology;
    let mut found = Vec::new();
    let violation =
        |breach, other: Option<String>, what: &str, rule: &str, source: &str, draft| Violation {
            node: id.to_owned(),
            breach,
            other,
            what: what.to_owned(),
            rule: rule.to_owned(),
            source: source.to_owned(),
            draft,
        };
    // Parts: what it must have, and what it must not.
    for rule in ontology.part_rules() {
        if !kinds.is_a(kind, &rule.kind) {
            continue;
        }
        let matching: Vec<&String> = inputs
            .parts
            .iter()
            .filter(|(_, k)| k.as_deref().is_some_and(|k| kinds.is_a(k, &rule.part)))
            .map(|(id, _)| id)
            .collect();
        match rule.effect {
            KindEffect::Must if matching.is_empty() => found.push(violation(
                Breach::MissingPart,
                None,
                &rule.part,
                &rule.sentence,
                &rule.source,
                rule.draft,
            )),
            KindEffect::MustNot => {
                for part in matching {
                    found.push(violation(
                        Breach::ForbiddenPart,
                        Some(part.clone()),
                        &rule.part,
                        &rule.sentence,
                        &rule.source,
                        rule.draft,
                    ));
                }
            }
            _ => {}
        }
    }
    // Measures: the kind's rules on its own signals.
    for rule in ontology.expected(kind) {
        let has = rule
            .alternatives
            .iter()
            .any(|a| inputs.measures.contains(&a.measure));
        let draft = ontology.is_draft_source(&rule.source);
        let what = rule
            .alternatives
            .iter()
            .map(|a| a.measure.as_str())
            .collect::<Vec<_>>()
            .join(" or ");
        match rule.effect {
            ExpectationEffect::Required if !has && rule.condition.is_none() => {
                found.push(violation(
                    Breach::MissingMeasure,
                    None,
                    &what,
                    &rule.sentence,
                    &rule.source,
                    draft,
                ))
            }
            ExpectationEffect::Forbidden if has => found.push(violation(
                Breach::ForbiddenMeasure,
                None,
                &what,
                &rule.sentence,
                &rule.source,
                draft,
            )),
            _ => {}
        }
    }
    // Relations out: forbidden ones, ones the packs allow only between other kinds, missing ones.
    for (relation, to, to_kind) in &inputs.out {
        let Some(to_kind) = to_kind.as_deref() else {
            continue;
        };
        let rules: Vec<_> = ontology
            .relation_rules()
            .iter()
            .filter(|r| &r.relation == relation)
            .collect();
        let applies = |r: &&crate::mapping_ontology::RelationRule, kinds: &mut Kinds<'_>| {
            kinds.is_a(kind, &r.kind) && kinds.is_a(to_kind, &r.target)
        };
        if let Some(r) = rules
            .iter()
            .find(|r| r.effect == KindEffect::MustNot && applies(r, kinds))
        {
            found.push(violation(
                Breach::RelationForbidden,
                Some(to.clone()),
                relation,
                &r.sentence,
                &r.source,
                r.draft,
            ));
        } else if allowed_relations.contains(relation.as_str())
            && !rules
                .iter()
                .any(|r| r.effect != KindEffect::MustNot && applies(r, kinds))
        {
            // The words of the nearest allowed rule, so the person sees what is allowed.
            let example = rules.iter().find(|r| r.effect != KindEffect::MustNot);
            let (rule, source, draft) = example
                .map_or((String::new(), String::new(), false), |r| {
                    (r.sentence.clone(), r.source.clone(), r.draft)
                });
            found.push(violation(
                Breach::RelationNotAllowed,
                Some(to.clone()),
                relation,
                &rule,
                &source,
                draft,
            ));
        }
    }
    for rule in ontology.relation_rules() {
        if rule.effect != KindEffect::Must || !kinds.is_a(kind, &rule.kind) {
            continue;
        }
        // A link the packs forbid does not count as the one it must have.
        let has = inputs.out.iter().any(|(relation, to, to_kind)| {
            relation == &rule.relation
                && to_kind
                    .as_deref()
                    .is_some_and(|k| kinds.is_a(k, &rule.target))
                && !found.iter().any(|v: &Violation| {
                    v.breach == Breach::RelationForbidden && v.other.as_deref() == Some(to.as_str())
                })
        });
        if !has {
            found.push(violation(
                Breach::MissingRelation,
                None,
                &rule.relation,
                &rule.sentence,
                &rule.source,
                rule.draft,
            ));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The violations of one node, by node, for a view.
pub fn by_node(violations: &[Violation]) -> BTreeMap<&str, Vec<&Violation>> {
    let mut out: BTreeMap<&str, Vec<&Violation>> = BTreeMap::new();
    for v in violations {
        out.entry(v.node.as_str()).or_default().push(v);
    }
    out
}
