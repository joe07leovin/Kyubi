//! Compiled dictionary terms and mapping checks. All vocabulary and statements
//! arrive from explicitly selected data packs; this module selects no sample.

use std::collections::BTreeSet;
use std::fmt;

use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::col;

/// One equipment class or signal property of ONT-001.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    /// Comparison profile of the base language that supplied the term.
    pub(crate) word_fold: Option<std::sync::Arc<crate::Fold>>,
    /// Confirmed semantic role used by UDTs and faceplates.
    pub semantic_role: Option<String>,
    /// The stored value (`tank`, `temperature`).
    pub name: String,
    /// Other ways a plant writes it: matched whole, ignoring case (`temp`, `tk`, `running`).
    pub synonyms: Vec<String>,
    /// The classification-code first letter that means this property (`L` for level); properties only.
    pub isa_letter: Option<char>,
    /// The broader term of the same list this one is a kind of (`vessel` for `reactor`).
    pub parent: Option<String>,
    /// Signal properties a machine of this class must have (ADR 0017). Empty = no rule.
    pub must_have: Vec<String>,
    /// Signal properties a machine of this class may have.
    pub can_have: Vec<String>,
    /// Signal properties a machine of this class must not have.
    pub cannot_have: Vec<String>,
    /// Expected part classes on machines of this class.
    pub parts: Vec<String>,
    /// A measure that names what sort of signal it is (`value`), not what it measures: never read
    /// from a signal's name.
    pub generic: bool,
}

/// One entry in an [`EffectiveRules`] list, with the class that defined it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleEntry {
    /// The measure or part-class name.
    pub measure: String,
    /// The class in whose definition this entry was written.
    pub origin: String,
}

/// The effective rules for an equipment class: the union of its own rules and all ancestors',
/// most-specific first. Each measure appears at most once; if both a class and an ancestor define
/// it, the class's entry wins.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectiveRules {
    /// Measures a machine of this class must have.
    pub must_have: Vec<RuleEntry>,
    /// Measures a machine of this class may have.
    pub can_have: Vec<RuleEntry>,
    /// Measures a machine of this class must not have.
    pub cannot_have: Vec<RuleEntry>,
    /// Expected part classes.
    pub parts: Vec<RuleEntry>,
}

impl Term {
    /// A term with no synonyms, no ISA letter and no rule fields.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            word_fold: None,
            semantic_role: None,
            name: name.into(),
            synonyms: Vec::new(),
            isa_letter: None,
            parent: None,
            must_have: Vec::new(),
            can_have: Vec::new(),
            cannot_have: Vec::new(),
            parts: Vec::new(),
            generic: false,
        }
    }

    /// The same term, a kind of `parent`.
    #[must_use]
    pub fn with_parent(mut self, parent: impl Into<String>) -> Self {
        self.parent = Some(parent.into());
        self
    }

    /// The same term with these synonyms.
    #[must_use]
    pub fn with_synonyms<S: Into<String>>(mut self, synonyms: impl IntoIterator<Item = S>) -> Self {
        self.synonyms = synonyms.into_iter().map(Into::into).collect();
        self
    }

    /// The same term with this classification-code first letter.
    #[must_use]
    pub fn with_isa_letter(mut self, letter: char) -> Self {
        self.isa_letter = Some(letter);
        self
    }

    /// Compare names using this term's language pack. Older dictionaries
    /// retain their case-insensitive naming rules.
    pub(crate) fn word_key<'a>(&self, word: &'a str) -> std::borrow::Cow<'a, str> {
        let word = word.trim();
        match &self.word_fold {
            Some(rules) => crate::fold(word, rules).into(),
            None if !word.chars().any(char::is_uppercase) => word.into(),
            None => word.to_lowercase().into(),
        }
    }

    /// Whether the name or a synonym has the same comparison key.
    pub fn is_word(&self, word: &str) -> bool {
        if self.word_fold.is_none() {
            return self.name.eq_ignore_ascii_case(word)
                || self.synonyms.iter().any(|s| s.eq_ignore_ascii_case(word));
        }
        let key = self.word_key(word);
        !key.is_empty()
            && (self.word_key(&self.name) == key
                || self.synonyms.iter().any(|s| self.word_key(s) == key))
    }
}

/// A unit of measure: the code that is stored, how people write it, and what it measures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// The stored code (`degC`).
    pub code: String,
    /// How people write it, shown in the workbook (`°C`).
    pub display: String,
    /// The signal property a value in this unit measures, if it says so (`temperature`).
    pub measures: Option<String>,
}

impl Unit {
    /// Whether `text` is the code or the display form, ignoring case.
    fn is_written_as(&self, text: &str) -> bool {
        let text = text.trim();
        self.code.eq_ignore_ascii_case(text) || self.display.eq_ignore_ascii_case(text)
    }
}

/// How `code` is shown: its display form if the table knows the code, else `code` as it is.
pub fn unit_display<'a>(units: &'a [Unit], code: &'a str) -> &'a str {
    units
        .iter()
        .find(|u| u.is_written_as(code))
        .map_or(code, |u| u.display.as_str())
}

/// The code for text a person wrote (`°C` or `degC`): the table's code, else `text` as it is.
pub fn unit_code<'a>(units: &'a [Unit], text: &'a str) -> &'a str {
    units
        .iter()
        .find(|u| u.is_written_as(text))
        .map_or(text, |u| u.code.as_str())
}

/// The allowed `equipment_class` and `signal_property` values, and the words that suggest them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ontology {
    pub(crate) classes: Vec<Term>,
    pub(crate) properties: Vec<Term>,
    pub(crate) units: Vec<Unit>,
    pub(crate) structural: Vec<kyubi_context_contract::context::RelationshipRule>,
    pub(crate) statements: Vec<kyubi_context_contract::context::Expectation>,
    pub(crate) relations: Vec<(String, String, String, String)>,
    pub(crate) bindings: crate::dictionary_pack::Bindings,
    pub(crate) sorts: Vec<String>,
}

impl Ontology {
    /// An ontology with exactly these terms and units.
    pub fn new(classes: Vec<Term>, properties: Vec<Term>, units: Vec<Unit>) -> Self {
        Self {
            classes,
            properties,
            units,
            structural: Vec::new(),
            statements: Vec::new(),
            relations: Vec::new(),
            bindings: Default::default(),
            sorts: Vec::new(),
        }
    }

    /// The equipment classes, in file order.
    pub fn classes(&self) -> &[Term] {
        &self.classes
    }

    /// The signal properties, in file order.
    pub fn properties(&self) -> &[Term] {
        &self.properties
    }

    /// Whether `class` is a known equipment class.
    pub fn has_class(&self, class: &str) -> bool {
        self.classes.iter().any(|t| t.name == class)
    }

    /// Whether `class` is `ancestor` or a kind of it, through any number of parents (transitive,
    /// reflexive). False if either is unknown. Safe on a parent cycle: the walk is bounded.
    pub fn is_a(&self, class: &str, ancestor: &str) -> bool {
        if !self.has_class(class) || !self.has_class(ancestor) {
            return false;
        }
        let mut current = class;
        for _ in 0..=self.classes.len() {
            if current == ancestor {
                return true;
            }
            match self.parent_of(current) {
                Some(parent) => current = parent,
                None => return false,
            }
        }
        false
    }

    /// The classes strictly below `class`, at any depth, in list order. Empty if `class` is
    /// unknown or has no children.
    pub fn descendants(&self, class: &str) -> Vec<&str> {
        self.classes
            .iter()
            .map(|t| t.name.as_str())
            .filter(|name| *name != class && self.is_a(name, class))
            .collect()
    }

    pub(crate) fn parent_of(&self, class: &str) -> Option<&str> {
        self.classes
            .iter()
            .find(|t| t.name == class)
            .and_then(|t| t.parent.as_deref())
    }

    /// The effective rules for `class`: the union of its own rule fields and all ancestors', with
    /// the most-specific origin winning when the same measure appears at multiple levels.
    /// Returns an empty `EffectiveRules` for an unknown class.
    pub fn effective_rules(&self, class: &str) -> EffectiveRules {
        // Walk from the class up to the root; collect in most-specific-first order.
        let mut chain: Vec<&Term> = Vec::new();
        let mut current = class;
        for _ in 0..=self.classes.len() {
            let Some(term) = self.classes.iter().find(|t| t.name == current) else {
                break;
            };
            chain.push(term);
            match term.parent.as_deref() {
                Some(parent) => current = parent,
                None => break,
            }
        }
        fn collect(chain: &[&Term], get: fn(&Term) -> &Vec<String>) -> Vec<RuleEntry> {
            let mut seen = std::collections::HashSet::new();
            let mut result = Vec::new();
            for term in chain {
                for measure in get(term) {
                    if seen.insert(measure.clone()) {
                        result.push(RuleEntry {
                            measure: measure.clone(),
                            origin: term.name.clone(),
                        });
                    }
                }
            }
            result
        }
        EffectiveRules {
            must_have: collect(&chain, |t| &t.must_have),
            can_have: collect(&chain, |t| &t.can_have),
            cannot_have: collect(&chain, |t| &t.cannot_have),
            parts: collect(&chain, |t| &t.parts),
        }
    }

    /// Whether `property` is a known signal property.
    pub fn has_property(&self, property: &str) -> bool {
        self.properties.iter().any(|t| t.name == property)
    }

    /// The units table.
    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    /// The property an classification-code first letter means, if a property names it.
    pub fn measure_of_isa_letter(&self, letter: char) -> Option<&str> {
        self.properties
            .iter()
            .find(|t| t.isa_letter == Some(letter))
            .map(|t| t.name.as_str())
    }

    /// The class for an source type name or an equipment name, if sure: a type or name that is,
    /// or starts with, a class name (`TankType`, `Tank1`), or an equipment tag prefix that is one
    /// of a class's synonyms followed by digits (`TK-201`, `P101`).
    pub fn suggest_class(&self, type_name: Option<&str>, equipment_name: &str) -> Option<String> {
        type_name
            .and_then(|t| self.class_of_words(t, false))
            .or_else(|| self.class_of_words(equipment_name, true))
    }

    fn class_of_words(&self, text: &str, tag_prefix_allowed: bool) -> Option<String> {
        if let Some(term) = compound_term(&self.classes, text) {
            return Some(term.name.clone());
        }
        let letters: String = text
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let rest = &text[letters.len()..];
        let tag_like =
            rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_digit() || "-_ .".contains(c));
        // A whole class name at the start: `Tank1`, `TankType`, `PumpStation`.
        if let Some(term) = self
            .classes
            .iter()
            .find(|t| !letters.is_empty() && letters.starts_with(&t.name))
        {
            return Some(term.name.clone());
        }
        if !tag_prefix_allowed || !tag_like || rest.is_empty() {
            return None;
        }
        self.classes
            .iter()
            .find(|t| t.synonyms.iter().any(|s| s.eq_ignore_ascii_case(&letters)))
            .map(|t| t.name.clone())
    }

    /// The column the dictionary binds a signal's sort to (`signal_sort`), empty when none.
    pub fn sort_field(&self) -> &str {
        &self.bindings.sort
    }

    /// The property for a signal, if sure: its unit first, then its name (`Temperature`,
    /// `LevelHigh`, `Running`), then the classification-code first letter of a tag such as `LT-101` or `FIC201`.
    /// A generic word (`Value`) says what sort of signal it is, not what it measures: never read.
    pub fn suggest_property(&self, unit: Option<&str>, signal_name: &str) -> Option<String> {
        unit.and_then(|u| self.property_of_unit(u))
            .or_else(|| self.property_of_name(signal_name))
            // `TK201` is a tank, not a temperature controller.
            .or_else(|| {
                self.class_of_words(signal_name, true)
                    .is_none()
                    .then(|| self.property_of_isa_tag(signal_name))
                    .flatten()
            })
            .map(str::to_owned)
    }

    fn property_of_unit(&self, unit: &str) -> Option<&str> {
        self.units
            .iter()
            .find(|u| u.is_written_as(unit))
            .and_then(|u| u.measures.as_deref())
            .filter(|m| self.has_property(m))
    }

    /// A property named in a signal name: its first word that is a property's name or synonym
    /// (`Tank Level` gives level).
    fn property_of_name(&self, name: &str) -> Option<&str> {
        if let Some(term) = compound_term(&self.properties, name) {
            return (!term.generic).then_some(term.name.as_str());
        }
        let plain = name
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| !w.is_empty());
        let camel: Vec<&str> = camel_words(name).collect();
        // Two camel words read as one (`RunTime` is a runtime).
        let joined: Vec<String> = camel.windows(2).map(|w| w.concat()).collect();
        let found = |word: &str| {
            self.properties
                .iter()
                .find(|t| !t.generic && t.is_word(word))
                .map(|t| t.name.as_str())
        };
        // The head noun of a compound measure comes last (e.g. volume flow); a generic word
        // (`Value` in `pHValue`) is never it.
        plain
            .chain(camel.iter().rev().copied())
            .find_map(found)
            .or_else(|| joined.iter().find_map(|word| found(word)))
    }

    /// The classification-code first letter of an instrument tag: two to four capitals, then a separator or
    /// digits (`LT-101`, `FIC201`). A name like `Level` or `Boolean` is not a tag.
    fn property_of_isa_tag(&self, name: &str) -> Option<&str> {
        let letters = name.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        let rest = &name[letters..];
        let tag = (2..=4).contains(&letters)
            && name[..letters].chars().all(|c| c.is_ascii_uppercase())
            && rest.starts_with(|c: char| c.is_ascii_digit() || "-_ .".contains(c))
            && rest.contains(|c: char| c.is_ascii_digit());
        if !tag {
            return None;
        }
        self.measure_of_isa_letter(name.chars().next()?)
    }
}

/// Prefer the most specific compound name or an exact multi-word synonym.
fn compound_term<'a>(terms: &'a [Term], text: &str) -> Option<&'a Term> {
    let words = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .flat_map(camel_words)
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    terms
        .iter()
        .filter(|term| {
            (term.name.contains('-')
                && words
                    .strip_prefix(&term.name)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')))
                || term
                    .synonyms
                    .iter()
                    .any(|alias| alias.contains(' ') && alias.eq_ignore_ascii_case(text))
        })
        .max_by_key(|term| term.name.len())
}

/// The words of a CamelCase name (`TankLevelHigh` gives Tank, Level, High).
fn camel_words(name: &str) -> impl Iterator<Item = &str> {
    camel_split(name)
        .into_iter()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphabetic()))
        .filter(|w| !w.is_empty())
}

/// The words of a camel-case name: a new word starts at a capital after a small letter
/// (`busVoltage`) and at the last capital of a run followed by a small letter (`PVValue`).
/// A lone small letter before one capital stays one word (`pHValue` gives `pH`, `Value`).
pub(crate) fn camel_split(name: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let mut starts: Vec<usize> = vec![0];
    for k in 1..chars.len() {
        let (i, c) = chars[k];
        let p = chars[k - 1].1;
        let next_small = chars
            .get(k + 1)
            .is_some_and(|(_, n)| n.is_ascii_lowercase());
        let pair = k == 1 && p.is_ascii_lowercase() && !next_small;
        if (p.is_ascii_lowercase() && c.is_ascii_uppercase() && !pair)
            || (p.is_ascii_uppercase() && c.is_ascii_uppercase() && next_small)
        {
            starts.push(i);
        }
    }
    starts.push(name.len());
    starts.windows(2).map(|w| &name[w[0]..w[1]]).collect()
}

/// Which ontology column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OntologyField {
    /// `equipment_class`.
    EquipmentClass,
    /// `signal_property`.
    SignalProperty,
}

impl OntologyField {
    /// The column's name.
    pub fn column(self) -> &'static str {
        match self {
            Self::EquipmentClass => col::EQUIPMENT_CLASS,
            Self::SignalProperty => col::SIGNAL_PROPERTY,
        }
    }
}

/// A value that is not in the ontology. A warning, not an error: the row is still mapped, and the
/// value is collected as a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OntologyWarning {
    /// The row's number in the spreadsheet.
    pub row: usize,
    /// The row's device.
    pub device: String,
    /// The row's address.
    pub address: String,
    /// The column.
    pub field: OntologyField,
    /// The unknown value.
    pub value: String,
}

impl fmt::Display for OntologyWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "row {} ({}, {}): {} \"{}\" is not in the ontology; it is kept and proposed as a new value.",
            self.row,
            self.device,
            self.address,
            self.field.column(),
            self.value
        )
    }
}

/// What checking the ontology columns found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OntologyCheck {
    /// One warning per unknown value, in row order.
    pub warnings: Vec<OntologyWarning>,
    /// The distinct unknown values, as ontology proposals.
    pub proposals: BTreeSet<(OntologyField, String)>,
}

/// Checks `equipment_class` and `signal_property` of the rows that are `confirmed` (only those
/// are mapped on import). Empty cells are fine.
pub fn check_ontology(ontology: &Ontology, rows: &[RawMappingRow]) -> OntologyCheck {
    let mut check = OntologyCheck::default();
    for row in rows
        .iter()
        .filter(|r| r.status == MappingStatus::Confirmed.as_str())
    {
        let cells = [
            (OntologyField::EquipmentClass, &row.equipment_class),
            (OntologyField::SignalProperty, &row.signal_property),
        ];
        for (field, value) in cells {
            let known = match field {
                OntologyField::EquipmentClass => ontology.has_class(value),
                OntologyField::SignalProperty => ontology.has_property(value),
            };
            if value.is_empty() || known {
                continue;
            }
            check.warnings.push(OntologyWarning {
                row: row.row,
                device: row.device.clone(),
                address: row.address.clone(),
                field,
                value: value.clone(),
            });
            check.proposals.insert((field, value.clone()));
        }
    }
    check
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::{Ontology, Term, Unit};

    /// A small ontology shaped like ONT-001 (the shipped file is tested in `kyubi-bin`).
    pub(crate) fn ontology() -> Ontology {
        let unit = |code: &str, display: &str, measures: Option<&str>| Unit {
            code: code.into(),
            display: display.into(),
            measures: measures.map(Into::into),
        };
        let vessel = {
            let mut t = Term::new("vessel");
            t.can_have = vec![
                "level".into(),
                "temperature".into(),
                "pressure".into(),
                "weight".into(),
            ];
            t
        };
        let tank = {
            let mut t = Term::new("tank")
                .with_synonyms(["tk", "tnk"])
                .with_parent("vessel");
            t.must_have = vec!["level".into()];
            t.can_have = vec!["temperature".into()];
            t
        };
        Ontology::new(
            vec![
                tank,
                vessel,
                Term::new("reactor")
                    .with_synonyms(["r", "rx", "rct"])
                    .with_parent("vessel"),
                Term::new("pump").with_synonyms(["p", "pu", "pmp"]),
                Term::new("agitator").with_synonyms(["ag", "agt"]),
                Term::new("centrifuge").with_synonyms(["cf"]),
                Term::new("valve").with_synonyms(["xv", "fv", "cv", "hv"]),
                Term::new("scrubber").with_synonyms(["sc", "scr"]),
                Term::new("compressor").with_synonyms(["k", "cp"]),
                Term::new("heat-exchanger").with_synonyms(["hx", "exchanger"]),
            ],
            vec![
                Term::new("level").with_isa_letter('L'),
                Term::new("temperature")
                    .with_synonyms(["temp"])
                    .with_isa_letter('T'),
                Term::new("pressure")
                    .with_synonyms(["press"])
                    .with_isa_letter('P'),
                Term::new("flow").with_isa_letter('F'),
                Term::new("speed")
                    .with_synonyms(["rpm"])
                    .with_isa_letter('S'),
                Term::new("position").with_isa_letter('Z'),
                Term::new("state").with_synonyms(["running", "on", "off", "open", "closed"]),
                Term::new("analysis").with_isa_letter('A'),
                Term::new("ph"),
                Term::new("weight").with_isa_letter('W'),
                Term::new("power"),
                Term::new("count"),
            ],
            vec![
                unit("degC", "°C", Some("temperature")),
                unit("bar", "bar", Some("pressure")),
                unit("m3/h", "m³/h", Some("flow")),
                unit("rpm", "rpm", Some("speed")),
                unit("pct", "%", None),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::ontology as ont;
    use super::*;

    fn some(s: &str) -> Option<String> {
        Some(s.to_owned())
    }

    fn tree() -> Ontology {
        Ontology::new(
            vec![
                Term::new("vessel"),
                Term::new("reactor").with_parent("vessel"),
                Term::new("batch-reactor").with_parent("reactor"),
                Term::new("tank").with_parent("vessel"),
                Term::new("pump"),
            ],
            Vec::new(),
            Vec::new(),
        )
    }

    #[test]
    fn is_a_is_transitive_and_reflexive() {
        let o = tree();
        assert!(o.is_a("batch-reactor", "vessel"));
        assert!(o.is_a("reactor", "vessel"));
        assert!(o.is_a("vessel", "vessel"));
        assert!(!o.is_a("vessel", "reactor"));
        assert!(!o.is_a("pump", "vessel"));
        assert!(!o.is_a("batch-reactor", "nope"));
        assert!(!o.is_a("nope", "nope"));
    }

    #[test]
    fn descendants_are_all_depths_below_and_not_the_class() {
        let o = tree();
        assert_eq!(
            o.descendants("vessel"),
            ["reactor", "batch-reactor", "tank"]
        );
        assert_eq!(o.descendants("reactor"), ["batch-reactor"]);
        assert!(o.descendants("pump").is_empty());
        assert!(o.descendants("nope").is_empty());
    }

    #[test]
    fn a_parent_cycle_does_not_hang() {
        let o = Ontology::new(
            vec![
                Term::new("a").with_parent("b"),
                Term::new("b").with_parent("a"),
            ],
            Vec::new(),
            Vec::new(),
        );
        assert!(!o.is_a("a", "c"));
        assert!(o.is_a("a", "b"));
    }

    #[test]
    fn class_from_type_name_then_tag_prefix() {
        assert_eq!(
            ont().suggest_class(Some("TankType"), "Whatever"),
            some("tank")
        );
        assert_eq!(ont().suggest_class(None, "TK-201"), some("tank"));
        assert_eq!(ont().suggest_class(None, "P101"), some("pump"));
        assert_eq!(ont().suggest_class(None, "Tank1"), some("tank"));
        assert_eq!(ont().suggest_class(None, "HX-3"), some("heat-exchanger"));
    }

    #[test]
    fn class_is_blank_when_unsure() {
        assert_eq!(ont().suggest_class(None, "Basic"), None);
        assert_eq!(
            ont().suggest_class(None, "P"),
            None,
            "a bare letter is no tag"
        );
        assert_eq!(ont().suggest_class(None, "Rack"), None);
        assert_eq!(ont().suggest_class(Some("FolderType"), "Fast"), None);
    }

    #[test]
    fn a_new_synonym_in_the_data_is_all_a_new_word_needs() {
        let mut classes = vec![Term::new("tank").with_synonyms(["tk"])];
        assert_eq!(
            Ontology::new(classes.clone(), vec![], vec![]).suggest_class(None, "SL-4"),
            None
        );
        classes[0].synonyms.push("sl".into());
        assert_eq!(
            Ontology::new(classes, vec![], vec![]).suggest_class(None, "SL-4"),
            some("tank")
        );
    }

    #[test]
    fn property_from_unit_name_synonym_or_isa_letter() {
        assert_eq!(ont().suggest_property(Some("bar"), "X"), some("pressure"));
        assert_eq!(ont().suggest_property(Some("°C"), "X"), some("temperature"));
        assert_eq!(ont().suggest_property(None, "TankLevelHigh"), some("level"));
        assert_eq!(ont().suggest_property(None, "Temp"), some("temperature"));
        assert_eq!(ont().suggest_property(None, "Running"), some("state"));
        assert_eq!(ont().suggest_property(None, "ValveOpen"), some("state"));
        assert_eq!(ont().suggest_property(None, "LT-101"), some("level"));
        assert_eq!(ont().suggest_property(None, "FIC201"), some("flow"));
    }

    #[test]
    fn property_is_blank_when_unsure() {
        assert_eq!(ont().suggest_property(None, "Boolean"), None);
        assert_eq!(ont().suggest_property(Some("%"), "FastUInt1"), None);
        assert_eq!(ont().suggest_property(None, "StepUp"), None);
        assert_eq!(ont().suggest_property(None, "Level"), some("level"));
    }

    #[test]
    fn units_show_as_people_write_them_and_are_stored_as_codes() {
        let ont = ont();
        let units = ont.units();
        assert_eq!(unit_display(units, "degC"), "°C");
        assert_eq!(unit_code(units, "°C"), "degC");
        assert_eq!(unit_code(units, " DEGC "), "degC");
        assert_eq!(
            unit_code(units, "furlong"),
            "furlong",
            "unknown stays as typed"
        );
        assert_eq!(unit_display(units, "furlong"), "furlong");
    }

    #[test]
    fn term_new_has_empty_rule_fields() {
        let t = Term::new("pump");
        assert!(t.must_have.is_empty());
        assert!(t.can_have.is_empty());
        assert!(t.cannot_have.is_empty());
        assert!(t.parts.is_empty());
    }

    #[test]
    fn effective_rules_union_with_origin_most_specific_first() {
        let o = ont();
        let rules = o.effective_rules("tank");
        // tank must_have: level (from tank)
        assert_eq!(
            rules.must_have,
            vec![RuleEntry {
                measure: "level".into(),
                origin: "tank".into()
            }]
        );
        // tank can_have: temperature (from tank), then level/pressure/weight from vessel (level
        // is already seen from must_have? No — must_have and can_have are separate lists)
        let can_have_measures: Vec<&str> =
            rules.can_have.iter().map(|e| e.measure.as_str()).collect();
        assert!(
            can_have_measures.contains(&"temperature"),
            "{can_have_measures:?}"
        );
        assert!(
            can_have_measures.contains(&"pressure"),
            "{can_have_measures:?}"
        );
        assert!(
            can_have_measures.contains(&"weight"),
            "{can_have_measures:?}"
        );
        // temperature defined by tank (more specific), not vessel
        let temp = rules
            .can_have
            .iter()
            .find(|e| e.measure == "temperature")
            .unwrap();
        assert_eq!(temp.origin, "tank");
        // pressure defined by vessel (ancestor)
        let press = rules
            .can_have
            .iter()
            .find(|e| e.measure == "pressure")
            .unwrap();
        assert_eq!(press.origin, "vessel");
    }

    #[test]
    fn effective_rules_for_unknown_class_is_empty() {
        let o = ont();
        assert_eq!(o.effective_rules("nope"), EffectiveRules::default());
    }

    #[test]
    fn effective_rules_for_class_with_no_rules_is_empty() {
        let o = ont();
        let rules = o.effective_rules("pump");
        assert!(rules.must_have.is_empty());
        assert!(rules.can_have.is_empty());
    }

    #[test]
    fn unknown_values_warn_and_become_proposals_for_confirmed_rows_only() {
        let row = |n, status: &str, class: &str, property: &str| RawMappingRow {
            row: n,
            device: "d".into(),
            address: "a".into(),
            status: status.into(),
            equipment_class: class.into(),
            signal_property: property.into(),
            ..RawMappingRow::default()
        };
        let rows = [
            row(2, "confirmed", "tank", "level"),
            row(3, "confirmed", "silo", ""),
            row(4, "suggested", "silo", "mood"),
            row(5, "confirmed", "silo", "mood"),
        ];
        let check = check_ontology(&ont(), &rows);
        assert_eq!(check.warnings.len(), 3);
        assert_eq!(check.proposals.len(), 2);
        assert_eq!(
            check.warnings[0].to_string(),
            "row 3 (d, a): equipment_class \"silo\" is not in the ontology; it is kept and proposed as a new value."
        );
    }
}
