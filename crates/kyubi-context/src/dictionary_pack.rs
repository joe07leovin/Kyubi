//! Selected, bounded dictionary packs. Spoken grammar and semantic words are data.
use crate::mapping_ontology::{Ontology, Term, Unit};
use kyubi_context_contract::context::{
    ContextResolver, Expectation, ExpectationEffect, ExpectedSignal, Knowledge, PointMeaning,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::Path,
};
/// Dictionary selection uses the same explicit directory/identifier contract as naming.
pub type Selection = crate::naming_pack::Selection;
/// Pack-declared destinations of semantic assertions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bindings {
    /// Machine-kind column.
    pub kind: String,
    /// Quantity column.
    pub measure: String,
    /// Signal-category column.
    pub sort: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    name: String,
    description: String,
    #[serde(default)]
    synonyms: Vec<String>,
    isa_letter: Option<char>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    code: String,
    display: String,
    measures: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Required,
    Usual,
    Allowed,
    Forbidden,
    Parent,
    Part,
    Exclusive,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Verb {
    text: String,
    action: Action,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grammar {
    not_both: Option<String>,
    #[serde(default)]
    cardinalities: BTreeMap<String, kyubi_context_contract::context::Cardinality>,
    verbs: Vec<Verb>,
    condition: String,
    one_of: String,
    separator: String,
    sort: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    id: String,
    version: String,
    #[serde(default)]
    extends: Vec<String>,
    grammar: Grammar,
    #[serde(default)]
    bindings: Bindings,
    #[serde(default)]
    equipment_classes: Vec<Word>,
    #[serde(default)]
    signal_properties: Vec<Word>,
    #[serde(default)]
    units: Vec<Measure>,
    #[serde(default)]
    sorts: Vec<String>,
    #[serde(default)]
    sentences: Vec<String>,
    /// Which relations a kind must, can or must not have to another kind.
    #[serde(default)]
    relation_rules: Vec<RelationRuleData>,
    #[serde(default)]
    draft: bool,
}

/// One relation rule as written in a pack.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RelationRuleData {
    kind: String,
    relation: String,
    target: String,
    /// "must", "can" or "must_not".
    effect: String,
}
/// Captured dictionary, including descriptions for presentation. Never implicitly selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dictionary {
    /// Selected identifiers in layer order.
    pub id: String,
    /// Selected implementation/data versions in layer order.
    pub version: String,
    /// Compiled semantics used by the existing mapping checker and suggester.
    pub ontology: Ontology,
    /// Meanings keyed by their declared term identity.
    pub descriptions: BTreeMap<String, String>,
    /// A draft remains explicitly identified when layered.
    pub draft: bool,
}
impl Default for Dictionary {
    fn default() -> Self {
        Self {
            id: String::new(),
            version: String::new(),
            ontology: Ontology::new(vec![], vec![], vec![]),
            descriptions: BTreeMap::new(),
            draft: false,
        }
    }
}
fn valid(value: &str) -> bool {
    !value.trim().is_empty() && value == value.trim() && !value.chars().any(char::is_control)
}
fn fail(source: &str, sentence: &str, reason: &str) -> String {
    format!("{source}: \"{sentence}\": {reason}")
}
impl Dictionary {
    /// Reuse regular-file discovery and the shared total byte budget. Empty selects nothing.
    pub fn load(directory: &Path, ids: &[String], budget: NonZeroUsize) -> Result<Self, String> {
        if ids.is_empty() {
            return Ok(Self::default());
        }
        let mut catalog = BTreeMap::new();
        for (path, text) in crate::pack_files::documents(directory, budget, "dictionary")? {
            let source = path.display().to_string();
            let pack: Pack = toml::from_str(&text).map_err(|error| format!("{source}: {error}"))?;
            if !valid(&pack.id)
                || !valid(&pack.version)
                || catalog.insert(pack.id.clone(), (pack, source)).is_some()
            {
                return Err("empty or duplicate dictionary identity/version".into());
            }
        }
        let mut result = Self::default();
        let mut selected = BTreeSet::new();
        for id in ids {
            let (pack, source) = catalog
                .get(id)
                .ok_or_else(|| format!("unknown dictionary pack: {id}"))?;
            if !selected.insert(id.clone()) {
                return Err(format!("duplicate dictionary selection: {id}"));
            }
            if pack
                .extends
                .iter()
                .any(|parent| parent == id || !selected.contains(parent))
            {
                return Err(format!(
                    "{source}: select dictionary parents before their child"
                ));
            }
            result.apply(pack, source)?;
        }
        Ok(result)
    }
    fn apply(&mut self, pack: &Pack, source: &str) -> Result<(), String> {
        let ontology = &mut self.ontology;
        for (old, new) in [
            (&mut ontology.bindings.kind, &pack.bindings.kind),
            (&mut ontology.bindings.measure, &pack.bindings.measure),
            (&mut ontology.bindings.sort, &pack.bindings.sort),
        ] {
            if !old.is_empty() && !new.is_empty() && old != new {
                return Err(format!(
                    "{source}: child changes dictionary field binding {old} to {new}"
                ));
            }
            if !new.is_empty() {
                old.clone_from(new);
            }
        }
        for (terms, additions) in [
            (&mut ontology.classes, &pack.equipment_classes),
            (&mut ontology.properties, &pack.signal_properties),
        ] {
            for word in additions {
                if !valid(&word.name)
                    || word.name.chars().any(char::is_whitespace)
                    || !valid(&word.description)
                {
                    return Err(format!("{source}: invalid dictionary term {}", word.name));
                }
                if let Some(old) = terms.iter_mut().find(|term| term.name == word.name) {
                    if old.isa_letter != word.isa_letter && word.isa_letter.is_some() {
                        return Err(format!("{source}: child changes letter for {}", word.name));
                    }
                    for synonym in &word.synonyms {
                        if !old.synonyms.contains(synonym) {
                            old.synonyms.push(synonym.clone());
                        }
                    }
                } else {
                    let mut term = Term::new(&word.name).with_synonyms(word.synonyms.clone());
                    term.isa_letter = word.isa_letter;
                    terms.push(term);
                }
                self.descriptions
                    .entry(word.name.clone())
                    .or_insert_with(|| word.description.clone());
            }
            let mut words = BTreeSet::new();
            for term in terms.iter() {
                for word in std::iter::once(&term.name).chain(&term.synonyms) {
                    if !valid(word) || !words.insert(word.to_lowercase()) {
                        return Err(format!(
                            "{source}: duplicate or invalid dictionary word {word}"
                        ));
                    }
                }
            }
        }
        let mut letters = BTreeSet::new();
        for term in &ontology.properties {
            if let Some(letter) = term.isa_letter
                && !letters.insert(letter)
            {
                return Err(format!(
                    "{source}: duplicate classification letter {letter}"
                ));
            }
        }
        for value in &pack.sorts {
            if !valid(value) {
                return Err(format!("{source}: invalid sort"));
            }
            if !ontology.sorts.contains(value) {
                ontology.sorts.push(value.clone());
            }
        }
        for unit in &pack.units {
            if !valid(&unit.code)
                || !valid(&unit.display)
                || unit
                    .measures
                    .as_ref()
                    .is_some_and(|m| !ontology.has_property(m))
            {
                return Err(format!("{source}: invalid unit {}", unit.code));
            }
            let unit = Unit {
                code: unit.code.clone(),
                display: unit.display.clone(),
                measures: unit.measures.clone(),
            };
            if let Some(old) = ontology.units.iter().find(|old| old.code == unit.code) {
                if old != &unit {
                    return Err(format!("{source}: child changes unit {}", unit.code));
                }
            } else {
                ontology.units.push(unit);
            }
        }
        let mut unit_forms = BTreeSet::new();
        for unit in &ontology.units {
            let code = unit.code.to_lowercase();
            let display = unit.display.to_lowercase();
            if !unit_forms.insert(code.clone()) || (display != code && !unit_forms.insert(display))
            {
                return Err(format!("{source}: duplicate unit spelling {}", unit.code));
            }
        }
        let grammar = &pack.grammar;
        if [
            &grammar.condition,
            &grammar.one_of,
            &grammar.separator,
            &grammar.sort,
        ]
        .iter()
        .any(|word| !valid(word))
            || grammar.verbs.is_empty()
        {
            return Err(format!("{source}: incomplete grammar table"));
        }
        for (word, bounds) in &grammar.cardinalities {
            if !valid(word) || bounds.max.is_some_and(|max| max < bounds.min) {
                return Err(format!("{source}: invalid cardinality {word}"));
            }
        }
        if grammar.not_both.as_ref().is_some_and(|word| !valid(word)) {
            return Err(format!("{source}: invalid exclusion separator"));
        }
        let mut verbs = BTreeSet::new();
        for verb in &grammar.verbs {
            if !valid(&verb.text) || !verbs.insert(&verb.text) {
                return Err(format!("{source}: empty or duplicate verb"));
            }
        }
        if pack.draft {
            self.ontology.draft_sources.insert(source.to_owned());
        }
        for sentence in &pack.sentences {
            self.sentence(sentence, grammar, source, pack.draft)?;
        }
        for rule in &pack.relation_rules {
            let effect = match rule.effect.as_str() {
                "must" => crate::mapping_ontology::KindEffect::Must,
                "can" => crate::mapping_ontology::KindEffect::Can,
                "must_not" => crate::mapping_ontology::KindEffect::MustNot,
                _ => {
                    return Err(format!(
                        "{source}: relation rule effect must be must, can or must_not"
                    ));
                }
            };
            if !self.ontology.has_class(&rule.kind)
                || !self.ontology.has_class(&rule.target)
                || !valid(&rule.relation)
            {
                return Err(format!(
                    "{source}: relation rule {} {} {} names an unknown kind or relation",
                    rule.kind, rule.relation, rule.target
                ));
            }
            let words = match effect {
                crate::mapping_ontology::KindEffect::Must => "must",
                crate::mapping_ontology::KindEffect::Can => "can",
                crate::mapping_ontology::KindEffect::MustNot => "must not",
            };
            let sentence = format!("{} {words} {} {}", rule.kind, rule.relation, rule.target);
            if self.ontology.relation_rules.iter().any(|r| {
                r.kind == rule.kind && r.relation == rule.relation && r.target == rule.target
            }) {
                return Err(format!("{source}: relation rule repeated: {sentence}"));
            }
            self.ontology
                .relation_rules
                .push(crate::mapping_ontology::RelationRule {
                    kind: rule.kind.clone(),
                    relation: rule.relation.clone(),
                    target: rule.target.clone(),
                    effect,
                    sentence,
                    source: source.to_owned(),
                    draft: pack.draft,
                });
        }
        self.validate(source)?;
        if !self.id.is_empty() {
            self.id.push_str(" + ");
            self.version.push_str(" + ");
        }
        self.id.push_str(&pack.id);
        self.version.push_str(&pack.version);
        self.draft |= pack.draft;
        Ok(())
    }
    fn part_rule(
        &mut self,
        kind: &str,
        part: &str,
        effect: crate::mapping_ontology::KindEffect,
        sentence: &str,
        source: &str,
        draft: bool,
    ) {
        if !self
            .ontology
            .part_rules
            .iter()
            .any(|r| r.kind == kind && r.part == part && r.effect == effect)
        {
            self.ontology
                .part_rules
                .push(crate::mapping_ontology::PartRule {
                    kind: kind.into(),
                    part: part.into(),
                    effect,
                    sentence: sentence.into(),
                    source: source.into(),
                    draft,
                });
        }
    }
    fn sentence(
        &mut self,
        sentence: &str,
        grammar: &Grammar,
        source: &str,
        draft: bool,
    ) -> Result<(), String> {
        let bad = |reason: &str| fail(source, sentence, reason);
        let (kind, rest) = sentence
            .split_once(' ')
            .ok_or_else(|| bad("expected a kind and a verb"))?;
        if !self.ontology.has_class(kind) && !self.ontology.has_property(kind) {
            return Err(bad("unknown kind"));
        }
        let (verb, rest) = grammar
            .verbs
            .iter()
            .filter_map(|v| {
                rest.strip_prefix(&format!("{} ", v.text))
                    .map(|rest| (v, rest))
            })
            .max_by_key(|(v, _)| v.text.len())
            .ok_or_else(|| bad("unknown verb"))?;
        let (what, condition) = rest
            .split_once(&format!(" {} ", grammar.condition))
            .map_or((rest, None), |(what, c)| (what, Some(c.to_owned())));
        if condition
            .as_ref()
            .is_some_and(|c| !self.ontology.has_class(c) && !self.ontology.has_property(c))
        {
            return Err(bad("unknown condition"));
        }
        let (what, cardinality) = grammar
            .cardinalities
            .iter()
            .filter(|_| !what.starts_with(&format!("{} ", grammar.one_of)))
            .filter_map(|(word, bounds)| {
                what.strip_prefix(&format!("{word} "))
                    .map(|rest| (word.len(), rest, *bounds))
            })
            .max_by_key(|(length, _, _)| *length)
            .map_or((what, None), |(_, rest, bounds)| (rest, Some(bounds)));
        if matches!(verb.action, Action::Parent | Action::Part) {
            if (matches!(verb.action, Action::Parent) && cardinality.is_some())
                || condition.is_some()
                || !(if self.ontology.has_class(kind) {
                    self.ontology.has_class(what)
                } else {
                    matches!(verb.action, Action::Parent) && self.ontology.has_property(what)
                })
            {
                return Err(bad(
                    "expected an unconditional known component or parent kind",
                ));
            }
            if matches!(verb.action, Action::Parent) {
                if let Some(old) = self
                    .ontology
                    .relations
                    .iter()
                    .find(|(child, _, _, _)| child == kind)
                    && old.1 != what
                {
                    return Err(format!(
                        "{} contradicts {}",
                        bad("parent differs"),
                        fail(&old.3, &old.2, "earlier parent")
                    ));
                }
                self.ontology.relations.push((
                    kind.into(),
                    what.into(),
                    sentence.into(),
                    source.into(),
                ));
                if let Some(term) = self
                    .ontology
                    .classes
                    .iter_mut()
                    .chain(self.ontology.properties.iter_mut())
                    .find(|t| t.name == kind)
                {
                    term.parent = Some(what.into());
                }
            } else {
                if let Some(term) = self.ontology.classes.iter_mut().find(|t| t.name == kind)
                    && !term.parts.iter().any(|p| p == what)
                {
                    term.parts.push(what.into());
                }
                // "has part" is a part every machine of the kind must have.
                self.part_rule(
                    kind,
                    what,
                    crate::mapping_ontology::KindEffect::Must,
                    sentence,
                    source,
                    draft,
                );
            }
            self.ontology
                .structural
                .push(kyubi_context_contract::context::RelationshipRule {
                    kind: kind.into(),
                    target: what.into(),
                    relationship: if matches!(verb.action, Action::Parent) {
                        kyubi_context_contract::context::RelationshipKind::Inherits
                    } else {
                        kyubi_context_contract::context::RelationshipKind::Contains
                    },
                    cardinality,
                    sentence: sentence.into(),
                    source: source.into(),
                });
            return Ok(());
        }
        if !self.ontology.has_class(kind) {
            return Err(bad("expectations require a machine kind"));
        }
        // A kind as the object ("tank can have agitator"): a rule about its parts.
        if self.ontology.has_class(what) && !self.ontology.has_property(what) {
            let effect = match verb.action {
                Action::Required => crate::mapping_ontology::KindEffect::Must,
                Action::Usual | Action::Allowed => crate::mapping_ontology::KindEffect::Can,
                Action::Forbidden => crate::mapping_ontology::KindEffect::MustNot,
                _ => return Err(bad("a part rule is must have, can have or must not have")),
            };
            if cardinality.is_some() || condition.is_some() {
                return Err(bad("a part rule carries no count or condition"));
            }
            self.part_rule(kind, what, effect, sentence, source, draft);
            return Ok(());
        }
        if cardinality.is_some() && matches!(verb.action, Action::Forbidden) {
            return Err(bad("a prohibition cannot declare a positive count"));
        }
        if cardinality.is_some_and(|bounds| bounds.max == Some(0))
            && matches!(verb.action, Action::Required)
        {
            return Err(bad("required membership contradicts a zero maximum"));
        }
        let exclusive = matches!(verb.action, Action::Exclusive);
        if exclusive && cardinality.is_some() {
            return Err(bad("exclusion cannot carry a member count"));
        }
        let alternatives = if exclusive {
            let separator = grammar
                .not_both
                .as_ref()
                .ok_or_else(|| bad("missing exclusion separator"))?;
            what.split(&format!(" {separator} ")).collect::<Vec<_>>()
        } else {
            what.strip_prefix(&format!("{} ", grammar.one_of))
                .map_or_else(
                    || vec![what],
                    |many| many.split(&format!(" {} ", grammar.separator)).collect(),
                )
        };
        if exclusive && alternatives.len() < 2 {
            return Err(bad("exclusion requires at least two alternatives"));
        }
        let mut signals = Vec::new();
        for target in alternatives {
            let (measure, sort) = target
                .split_once(&format!(" {} ", grammar.sort))
                .map_or((target, None), |(m, s)| (m, Some(s.to_owned())));
            if !self.ontology.has_property(measure)
                || sort
                    .as_ref()
                    .is_some_and(|s| !self.ontology.sorts.contains(s))
            {
                return Err(bad("unknown measure or sort"));
            }
            signals.push(ExpectedSignal {
                measure: measure.into(),
                sort,
            });
        }
        let effect = match verb.action {
            Action::Required => ExpectationEffect::Required,
            Action::Usual => ExpectationEffect::Usual,
            Action::Allowed | Action::Exclusive => ExpectationEffect::Allowed,
            Action::Forbidden => ExpectationEffect::Forbidden,
            _ => return Err(bad("invalid expectation verb")),
        };
        if signals
            .iter()
            .enumerate()
            .any(|(i, target)| signals[..i].contains(target))
        {
            return Err(bad("duplicate alternative"));
        }
        self.ontology.statements.push(Expectation {
            exclusive,
            cardinality,
            kind: kind.into(),
            effect,
            alternatives: signals,
            condition,
            sentence: sentence.into(),
            source: source.into(),
        });
        Ok(())
    }
    fn validate(&mut self, source: &str) -> Result<(), String> {
        let ontology = &self.ontology;
        for term in ontology.classes.iter().chain(&ontology.properties) {
            let mut ancestors = BTreeSet::new();
            let mut current = Some(term.name.as_str());
            while let Some(kind) = current {
                if !ancestors.insert(kind) {
                    let causes = ontology
                        .relations
                        .iter()
                        .filter(|(child, _, _, _)| ancestors.contains(child.as_str()))
                        .map(|(_, _, sentence, file)| fail(file, sentence, "parent link"))
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(format!(
                        "{source}: dictionary inheritance cycle at {kind}: {causes}"
                    ));
                }
                current = ontology
                    .classes
                    .iter()
                    .chain(&ontology.properties)
                    .find(|t| t.name == kind)
                    .and_then(|t| t.parent.as_deref());
            }
            let rules: Vec<_> = ontology
                .statements
                .iter()
                .filter(|rule| ancestors.contains(rule.kind.as_str()))
                .collect();
            let structural: Vec<_> = ontology
                .structural
                .iter()
                .filter(|rule| ancestors.contains(rule.kind.as_str()))
                .collect();
            for (index, left) in structural.iter().enumerate() {
                for right in &structural[index + 1..] {
                    if left.target == right.target
                        && left.relationship == right.relationship
                        && let (Some(a), Some(b)) = (left.cardinality, right.cardinality)
                        && (a.max.is_some_and(|max| b.min > max)
                            || b.max.is_some_and(|max| a.min > max))
                    {
                        return Err(format!(
                            "{} contradicts {}",
                            fail(&left.source, &left.sentence, "relationship count"),
                            fail(&right.source, &right.sentence, "relationship count")
                        ));
                    }
                }
            }
            for exclusion in rules.iter().filter(|rule| rule.exclusive) {
                let required: Vec<_> = rules
                    .iter()
                    .filter(|rule| {
                        !rule.exclusive
                            && rule.effect == ExpectationEffect::Required
                            && (rule.condition.is_none() || rule.condition == exclusion.condition)
                    })
                    .collect();
                let forced: Vec<_> = exclusion
                    .alternatives
                    .iter()
                    .filter_map(|target| {
                        required.iter().find(|rule| {
                            rule.alternatives.len() == 1 && rule.alternatives[0] == *target
                        })
                    })
                    .collect();
                if forced.len() > 1 {
                    let causes = forced
                        .iter()
                        .map(|rule| fail(&rule.source, &rule.sentence, "required"))
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(format!(
                        "{} contradicts {causes}",
                        fail(&exclusion.source, &exclusion.sentence, "exclusive")
                    ));
                }
            }
            for (index, left) in rules.iter().enumerate() {
                for right in &rules[index + 1..] {
                    if left.alternatives != right.alternatives || left.condition != right.condition
                    {
                        continue;
                    }
                    if let (Some(a), Some(b)) = (left.cardinality, right.cardinality)
                        && (a.max.is_some_and(|max| b.min > max)
                            || b.max.is_some_and(|max| a.min > max))
                    {
                        return Err(format!(
                            "{} contradicts {}",
                            fail(&left.source, &left.sentence, "count"),
                            fail(&right.source, &right.sentence, "count")
                        ));
                    }
                }
            }
            for positive in rules
                .iter()
                .filter(|r| !r.exclusive && r.effect != ExpectationEffect::Forbidden)
            {
                let forbidden: Vec<_> = rules
                    .iter()
                    .filter(|r| r.effect == ExpectationEffect::Forbidden)
                    .collect();
                if positive.alternatives.iter().all(|target| {
                    forbidden.iter().any(|r| {
                        r.alternatives.iter().any(|deny| {
                            deny.measure == target.measure
                                && (deny.sort.is_none() || deny.sort == target.sort)
                        })
                    })
                }) {
                    let causes = forbidden
                        .iter()
                        .map(|r| fail(&r.source, &r.sentence, "forbidden"))
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(format!(
                        "{} contradicts {causes}",
                        fail(&positive.source, &positive.sentence, "allowed/expected")
                    ));
                }
            }
        }
        // Existing evidence/checking APIs consume a compiled projection, never another parser.
        for rule in &self.ontology.statements {
            if rule.exclusive
                || rule.cardinality.is_some()
                || rule.condition.is_some()
                || rule.alternatives.len() != 1
                || rule.alternatives[0].sort.is_some()
            {
                continue;
            }
            if let Some(term) = self
                .ontology
                .classes
                .iter_mut()
                .find(|t| t.name == rule.kind)
            {
                let target = match rule.effect {
                    ExpectationEffect::Required => &mut term.must_have,
                    ExpectationEffect::Forbidden => &mut term.cannot_have,
                    _ => &mut term.can_have,
                };
                if !target.contains(&rule.alternatives[0].measure) {
                    target.push(rule.alternatives[0].measure.clone());
                }
            }
        }
        Ok(())
    }
}
impl ContextResolver for Ontology {
    fn relationships(&self, kind: &str) -> Vec<kyubi_context_contract::context::RelationshipRule> {
        self.structural
            .iter()
            .filter(|rule| self.is_a(kind, &rule.kind))
            .cloned()
            .collect()
    }
    fn resolve(
        &self,
        _fields: &BTreeMap<String, String>,
        address: &str,
    ) -> Result<
        kyubi_context_contract::context::ResolvedContext,
        kyubi_context_contract::context::ContextError,
    > {
        Ok(kyubi_context_contract::context::ResolvedContext {
            path: kyubi_context_contract::context::Path::Raw(address.into()),
            topic: address.into(),
            owner: None,
            name: None,
            role: None,
            edition: None,
        })
    }
    fn expected(&self, kind: &str) -> Vec<Expectation> {
        if !self.statements.is_empty() {
            return self
                .statements
                .iter()
                .filter(|rule| self.is_a(kind, &rule.kind))
                .cloned()
                .collect();
        }
        let rules = self.effective_rules(kind);
        [
            (ExpectationEffect::Required, rules.must_have),
            (ExpectationEffect::Allowed, rules.can_have),
            (ExpectationEffect::Forbidden, rules.cannot_have),
        ]
        .into_iter()
        .flat_map(|(effect, rules)| {
            rules.into_iter().map(move |rule| Expectation {
                exclusive: false,
                cardinality: None,
                kind: rule.origin,
                effect,
                alternatives: vec![ExpectedSignal {
                    measure: rule.measure,
                    sort: None,
                }],
                condition: None,
                sentence: String::new(),
                source: String::new(),
            })
        })
        .collect()
    }
    fn parts(&self, kind: &str) -> Vec<String> {
        self.effective_rules(kind)
            .parts
            .into_iter()
            .map(|part| part.measure)
            .collect()
    }
    fn point(
        &self,
        fields: &BTreeMap<String, String>,
        confirmed: &BTreeSet<String>,
    ) -> PointMeaning {
        let value = |key: &str, known: &dyn Fn(&str) -> bool| {
            fields
                .get(key)
                .filter(|value| confirmed.contains(key) && known(value))
                .map_or(Knowledge::Unsure, |v| Knowledge::Sure(v.clone()))
        };
        PointMeaning {
            kind: value(&self.bindings.kind, &|v| self.has_class(v)),
            measure: value(&self.bindings.measure, &|v| self.has_property(v)),
            sort: value(&self.bindings.sort, &|v| self.sorts.iter().any(|s| s == v)),
        }
    }
}
