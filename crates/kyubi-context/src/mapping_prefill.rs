//! Data-driven unapproved naming proposals and confirmed-correction learning.
use crate::mapping_evidence::EvidenceWeights;
use crate::mapping_suggest::strip_parent_prefix;
use crate::{
    mapping_ontology::Ontology,
    mapping_rules::{MappingStatus, RawMappingRow},
    mapping_schema::{MappingSchema, col},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
/// Immutable interchange filename, shared by existing store readers and writers.
pub const RULES_FILE: &str = include_str!("../../../context/rules-file.txt");
/// An arbitrary named destination and its operator-visible kind.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RuleMeans {
    /// Declared schema destination.
    pub field: String,
    /// Pack-owned operator label, preserved in interchange.
    pub label: String,
    /// Proposed value.
    pub text: String,
}
impl RuleMeans {
    /// Construct a named proposal; admission is checked against captured naming data.
    pub fn new(field: impl Into<String>, label: impl Into<String>, value: String) -> Self {
        Self {
            field: field.into(),
            label: label.into(),
            text: value,
        }
    }
    /// Captured operator label.
    pub fn kind(&self) -> &str {
        &self.label
    }
    /// Proposed text.
    pub fn value(&self) -> &str {
        &self.text
    }
    /// Resolve a manual kind through declared naming fields, never hardcoded aliases.
    pub fn from_kind(kind: &str, value: &str, schema: &MappingSchema) -> Option<Self> {
        if schema.namer().data().fields.is_empty() && !kind.trim().is_empty() {
            return Some(Self::new("", kind.trim(), value.trim().to_owned()));
        }
        schema
            .namer()
            .data()
            .fields
            .iter()
            .find(|field| {
                field
                    .rule_kind
                    .as_ref()
                    .is_some_and(|label| label.eq_ignore_ascii_case(kind.trim()))
            })
            .map(|field| {
                Self::new(
                    &field.name,
                    field.rule_kind.as_deref().unwrap_or_default(),
                    value.trim().to_owned(),
                )
            })
    }
}
/// Manual kinds in the pack's explicit interchange order.
pub fn rule_kinds(schema: &MappingSchema) -> Vec<&str> {
    let naming = schema.namer();
    let mut ordered: Vec<&str> = naming
        .data()
        .rule_fields
        .iter()
        .map(String::as_str)
        .collect();
    for field in &naming.data().fields {
        if field.rule_kind.is_some() && !ordered.contains(&field.name.as_str()) {
            ordered.push(&field.name);
        }
    }
    ordered
        .into_iter()
        .filter_map(|name| {
            naming
                .data()
                .fields
                .iter()
                .find(|field| field.name == name)?
                .rule_kind
                .as_deref()
        })
        .collect()
}
/// A substring match proposing one declared destination.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SiteRule {
    /// Case-insensitive source substring.
    pub contains: String,
    /// Declared destination and value.
    pub means: RuleMeans,
}
/// The levels of a slash-separated address.
fn split_levels(address: &str) -> Vec<String> {
    address
        .split('/')
        .filter(|level| !level.is_empty())
        .map(str::to_owned)
        .collect()
}
/// Split source names on structural separators.
pub fn split_tag(text: &str) -> Vec<String> {
    text.split(['/', '.', '_', '-', ' '])
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// First confirmed accompanying values for a declared key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    values: HashMap<(String, String), BTreeMap<String, String>>,
}
impl Known {
    /// Learn only relationships declared by the selected naming data.
    pub fn from_rows(rows: &[RawMappingRow], schema: &MappingSchema) -> Self {
        let mut known = Self::default();
        for row in rows
            .iter()
            .filter(|row| MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed))
        {
            for relation in &schema.namer().data().relations {
                let value = row.cell(&relation.key);
                if value.is_empty()
                    || relation
                        .values
                        .iter()
                        .all(|field| row.cell(field).is_empty())
                {
                    continue;
                }
                known
                    .values
                    .entry((relation.key.clone(), value.to_lowercase()))
                    .or_insert_with(|| {
                        relation
                            .values
                            .iter()
                            .map(|field| (field.clone(), row.cell(field).to_owned()))
                            .collect()
                    });
            }
        }
        known
    }
}
/// Named guesses; no hierarchy or role fields are compiled into this record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagGuess {
    /// Arbitrary declared cells.
    pub cells: BTreeMap<String, String>,
    /// Unapproved exclusion explanation.
    pub ignore_reason: Option<String>,
}
impl TagGuess {
    /// Read an absent value as empty text.
    pub fn cell(&self, field: &str) -> &str {
        self.cells.get(field).map_or("", String::as_str)
    }
    /// Set a named guess; empty values have one canonical representation.
    pub fn set(&mut self, field: &str, value: impl Into<String>) {
        let value = value.into();
        if field.is_empty() {
            return;
        }
        if value.is_empty() {
            self.cells.remove(field);
        } else {
            self.cells.insert(field.into(), value);
        }
    }
    /// Construct arbitrary named values.
    #[must_use]
    pub fn with_cells<const N: usize>(mut self, cells: [(&str, String); N]) -> Self {
        for (field, value) in cells {
            self.set(field, value);
        }
        self
    }
}
/// Injected recognition inputs, independent of any particular schema.
#[derive(Debug, Clone, Copy)]
pub struct Prefill<'a> {
    ontology: &'a Ontology,
    rules: &'a [SiteRule],
    known: &'a Known,
    schema: &'a MappingSchema,
    weights: Option<&'a EvidenceWeights>,
}
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in split_tag(name) {
        for part in crate::mapping_ontology::camel_split(&token) {
            let mut word = String::new();
            let mut previous: Option<char> = None;
            for c in part.chars() {
                if previous.is_some_and(|p| p.is_ascii_alphabetic() != c.is_ascii_alphabetic())
                    && !word.is_empty()
                {
                    out.push(std::mem::take(&mut word));
                }
                word.push(c.to_ascii_lowercase());
                previous = Some(c);
            }
            if !word.is_empty() {
                out.push(word);
            }
        }
    }
    out
}

fn windows(tokens: &[String]) -> Vec<String> {
    let mut out = tokens.to_vec();
    out.extend(tokens.windows(2).map(|w| format!("{} {}", w[0], w[1])));
    out
}
impl<'a> Prefill<'a> {
    /// Bind captured data and reviewed context.
    pub fn new(
        ontology: &'a Ontology,
        rules: &'a [SiteRule],
        known: &'a Known,
        schema: &'a MappingSchema,
    ) -> Self {
        Self {
            ontology,
            rules,
            known,
            schema,
            weights: None,
        }
    }
    /// Attaches evidence weights to disambiguate conflicting measure candidates for a known
    /// equipment class.
    #[must_use]
    pub fn with_weights(mut self, weights: &'a EvidenceWeights) -> Self {
        self.weights = Some(weights);
        self
    }
    fn slug(&self, tokens: &[String]) -> String {
        let all: Vec<String> = tokens.iter().flat_map(|t| words(t)).collect();
        self.schema
            .namer()
            .normalize_field(
                &self.schema.namer().data().targets.member,
                &all.join("-"),
                usize::MAX,
            )
            .unwrap_or_default()
    }
    fn number(&self, token: &str) -> bool {
        let digits = token.chars().take_while(char::is_ascii_digit).count();
        digits > 0
            && token[digits..].chars().all(|c| c.is_ascii_alphabetic())
            && token.len() - digits <= self.schema.namer().data().number_suffix_max
    }
    fn classification(&self, token: &str) -> Option<(String, String)> {
        let pack = self.schema.namer().data();
        let letters = token.chars().take_while(char::is_ascii_uppercase).count();
        let digits = &token[letters..];
        if letters < pack.code_min
            || letters > pack.code_max
            || letters == 0
            || !digits.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let alphabet = pack
            .fields
            .iter()
            .find(|field| field.name == pack.targets.code)
            .and_then(|field| field.function_letters.as_deref())
            .unwrap_or(&pack.function_letters);
        let mut chars = token[..letters].chars();
        let first = chars.next()?;
        chars
            .all(|c| alphabet.contains(c))
            .then(|| self.ontology.measure_of_isa_letter(first))
            .flatten()
            .map(|m| (m.into(), digits.into()))
    }
    fn code_in(&self, tokens: &[String]) -> Option<(String, String, Vec<usize>)> {
        for (i, token) in tokens.iter().enumerate() {
            let Some((measure, digits)) = self.classification(token) else {
                continue;
            };
            if self
                .ontology
                .suggest_class(None, &format!("{token}-1"))
                .is_some()
                || !self.ontology.has_property(&measure)
            {
                continue;
            }
            let (tag, span) = if digits.is_empty() {
                match tokens.get(i + 1).filter(|n| self.number(n)) {
                    Some(number) => (format!("{token}-{number}"), vec![i, i + 1]),
                    None => continue,
                }
            } else {
                (token.clone(), vec![i])
            };
            return Some((tag, measure, span));
        }
        None
    }
    fn object_in(&self, tokens: &[String]) -> Option<(String, String, Vec<usize>)> {
        let max = self.schema.namer().data().object_max;
        for (i, token) in tokens.iter().enumerate() {
            let letters = token.chars().take_while(char::is_ascii_alphabetic).count();
            let rest = &token[letters..];
            let (text, span) = if letters > 0 && letters <= max && self.number(rest) {
                (format!("{}-{}", &token[..letters], rest), vec![i])
            } else if letters == token.len() && (1..=max).contains(&letters) {
                match tokens.get(i + 1).filter(|n| self.number(n)) {
                    Some(number) => (format!("{token}-{number}"), vec![i, i + 1]),
                    None => continue,
                }
            } else {
                continue;
            };
            if let Some(class) = self.ontology.suggest_class(None, &text) {
                return Some((text, class, span));
            }
        }
        None
    }
    fn opaque_object_in(&self, tokens: &[String]) -> Option<(String, Vec<usize>)> {
        let naming = self.schema.namer();
        tokens.iter().enumerate().find_map(|(i, token)| {
            let letters = token.chars().take_while(char::is_ascii_uppercase).count();
            let digits = &token[letters..];
            let shaped = (1..=2).contains(&letters)
                && digits.len() >= 3
                && digits.chars().all(|c| c.is_ascii_digit());
            let matches_pattern = naming
                .data()
                .fields
                .iter()
                .any(|f| !f.patterns.is_empty() && naming.matches(&f.name, token));
            if !shaped || matches_pattern {
                return None;
            }
            let name = format!("{}-{digits}", &token[..letters]);
            let claimed = self.classification(token).is_some()
                || self.ontology.suggest_class(None, &name).is_some();
            (!claimed).then(|| (name, vec![i]))
        })
    }
    fn bare_code(&self, token: &str) -> Option<String> {
        if !(2..=3).contains(&token.len()) {
            return None;
        }
        let (measure, digits) = self.classification(token)?;
        let is_class = self
            .ontology
            .suggest_class(None, &format!("{token}-1"))
            .is_some();
        (digits.is_empty() && !is_class && self.ontology.has_property(&measure)).then_some(measure)
    }
    fn weighed_measure(
        &self,
        class: &str,
        uom: Option<&str>,
        own: &str,
        coded: Option<String>,
    ) -> Option<String> {
        let weights = self.weights?;
        if class.is_empty()
            || uom
                .and_then(|u| self.ontology.suggest_property(Some(u), ""))
                .is_some()
        {
            return None;
        }
        let mut candidates: Vec<(String, f64)> = Vec::new();
        if let Some(m) = coded {
            candidates.push((m, 0.85));
        }
        for token in split_tag(own) {
            if let Some(m) = self.ontology.suggest_property(None, &token) {
                candidates.push((m, 0.55));
            }
        }
        let distinct: BTreeSet<&str> = candidates.iter().map(|(m, _)| m.as_str()).collect();
        if distinct.len() < 2 {
            return None;
        }
        candidates
            .iter()
            .map(|(m, s)| (m, s * weights.theta(class, m)))
            .fold(None::<(&String, f64)>, |best, (m, score)| match best {
                Some((_, top)) if top >= score => best,
                _ => Some((m, score)),
            })
            .map(|(m, _)| m.clone())
    }
    fn grouping(&self, name: &str) -> bool {
        let naming = self.schema.namer();
        let lower = name.to_lowercase();
        !name.is_empty()
            && (naming
                .data()
                .fields
                .iter()
                .any(|field| !field.patterns.is_empty() && naming.matches(&field.name, name))
                || naming.data().groups.contains(&lower)
                || (naming
                    .data()
                    .plural_suffixes
                    .iter()
                    .any(|suffix| lower.ends_with(suffix))
                    && !lower.chars().any(|c| c.is_ascii_digit())))
    }
    /// Infer declared cells; manual rules override heuristics, never a review decision.
    pub fn guess<S: AsRef<str>>(
        &self,
        names: &[S],
        tag_name: &str,
        uom: Option<&str>,
        base: TagGuess,
    ) -> TagGuess {
        let naming = self.schema.namer();
        if naming.data().fields.is_empty() {
            return TagGuess::default();
        }
        let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
        let own = names.last().copied().unwrap_or(tag_name);
        let parent = names.iter().rev().nth(1).copied().unwrap_or_default();
        let signal = crate::mapping_suggest::strip_parent_prefix(own, parent).unwrap_or(own);
        let t = &naming.data().targets;
        let mut guess = base;
        let mut object_found = false;
        let mut used = Vec::new();
        let mut coded_measure: Option<String> = None;
        // An instrument tag is the point's own name or its parent's (`FIC101/PV`); a level
        // further up (`AREA3`, `PLC1`) or one the path already proposed is not one.
        let levels: Vec<String> = guess.cells.values().cloned().collect();
        for (depth, name) in names.iter().rev().enumerate() {
            let tokens = split_tag(name);
            if guess.cell(&t.code).is_empty()
                && (depth == 0 || (depth == 1 && !levels.iter().any(|level| level == name)))
                && let Some((tag, property, span)) = self.code_in(&tokens)
            {
                guess.set(&t.code, tag);
                coded_measure = Some(property.clone());
                guess.set(&t.property, property);
                if depth == 0 {
                    used.extend(span);
                }
            }
            if !object_found && let Some((object, class, span)) = self.object_in(&tokens) {
                object_found = true;
                guess.set(&t.object, object);
                guess.set(&t.class, class);
                if depth == 0 {
                    used.extend(span);
                }
            }
            for window in windows(&tokens) {
                for field in naming
                    .data()
                    .fields
                    .iter()
                    .filter(|field| !field.patterns.is_empty())
                {
                    if guess.cell(&field.name).is_empty() && naming.matches(&field.name, &window) {
                        guess.set(&field.name, window.clone());
                    }
                }
            }
        }
        let mut opaque_object = false;
        if !object_found
            && (guess.cell(&t.object).is_empty() || self.grouping(guess.cell(&t.object)))
            && let Some((object, span)) = self.opaque_object_in(&split_tag(own))
        {
            object_found = true;
            opaque_object = true;
            guess.set(&t.object, object);
            used.extend(span);
        }
        let mut bare_code = false;
        if opaque_object && guess.cell(&t.code).is_empty() {
            let tokens = split_tag(own);
            if let Some((at, measure)) = tokens
                .iter()
                .enumerate()
                .filter(|(i, _)| !used.contains(i))
                .find_map(|(i, token)| self.bare_code(token).map(|m| (i, m)))
            {
                used.push(at);
                bare_code = true;
                coded_measure = Some(measure.clone());
                if guess.cell(&t.property).is_empty() {
                    guess.set(&t.property, measure);
                }
            }
        }
        if !object_found && self.grouping(guess.cell(&t.object)) {
            guess.set(&t.object, "");
            guess.set(&t.class, "");
        }
        let parent = names.len().checked_sub(2).map_or("", |i| names[i]);
        let own_tokens = split_tag(strip_parent_prefix(own, parent).unwrap_or(own));
        let rest: Vec<String> = own_tokens
            .iter()
            .enumerate()
            .filter(|(i, token)| {
                !used.contains(i)
                    && !naming
                        .data()
                        .fields
                        .iter()
                        .any(|f| !f.patterns.is_empty() && naming.matches(&f.name, token))
            })
            .map(|(_, t)| t.clone())
            .collect();
        if used.is_empty() {
            let named = self.slug(&own_tokens);
            if !named.is_empty() {
                guess.set(&t.member, named);
            }
        } else if rest.is_empty() {
            guess.set(&t.member, guess.cell(&t.property).to_owned());
        } else if bare_code && !guess.cell(&t.property).is_empty() {
            let mut words = vec![guess.cell(&t.property).to_owned()];
            words.extend(rest.iter().cloned());
            guess.set(&t.member, self.slug(&words));
        } else {
            guess.set(&t.member, self.slug(&rest));
        }
        let single = if used.is_empty() { &own_tokens } else { &rest };
        if let [only] = single.as_slice()
            && let Some(property) = self.ontology.suggest_property(None, only)
            && property.starts_with(&only.to_lowercase())
        {
            guess.set(&t.member, property);
        }
        if guess.cell(&t.property).is_empty()
            && let Some(found) = self.ontology.suggest_property(uom, signal).or_else(|| {
                split_tag(signal)
                    .iter()
                    .find_map(|token| self.ontology.suggest_property(None, token))
            })
        {
            guess.set(&t.property, found);
        }
        if guess.cell(&t.code).is_empty()
            && let Some(chosen) =
                self.weighed_measure(guess.cell(&t.class), uom, signal, coded_measure)
        {
            guess.set(&t.property, chosen);
        }
        let all_words: Vec<String> = names.iter().flat_map(|name| words(name)).collect();
        let own_words = words(own);
        for field in &naming.data().fields {
            let selected = naming.word(&field.name, &own_words, own).or_else(|| {
                if field.local {
                    None
                } else {
                    naming.word(&field.name, &all_words, own)
                }
            });
            if let Some(rule) = selected {
                guess.set(&field.name, rule.value.clone());
            }
        }
        guess.ignore_reason = all_words
            .iter()
            .find_map(|word| {
                naming
                    .data()
                    .exclusions
                    .iter()
                    .find(|rule| rule.words.contains(word))
            })
            .map(|rule| rule.value.clone());
        for relation in &naming.data().relations {
            if let Some(values) = self.known.values.get(&(
                relation.key.clone(),
                guess.cell(&relation.key).to_lowercase(),
            )) {
                for (field, value) in values {
                    if guess.cell(field).is_empty() {
                        guess.set(field, value.clone());
                    }
                }
            }
        }
        let source = [names.join("/"), tag_name.to_owned()]
            .join("/")
            .to_lowercase();
        for rule in self.rules {
            if !rule.contains.is_empty()
                && source.contains(&rule.contains.to_lowercase())
                && naming.declares(&rule.means.field)
            {
                guess.set(&rule.means.field, rule.means.value());
            }
        }
        if let Some(limit) = self.schema.segment_limit()
            && let Some(normalized) =
                naming.normalize_field(&t.member, guess.cell(&t.member), limit)
        {
            guess.set(&t.member, normalized);
        }
        let role = guess.cell(&t.role);
        if !role.is_empty() && !self.schema.roles().iter().any(|r| r.id == role) {
            guess.set(&t.role, "");
        }
        guess.cells.retain(|field, _| naming.declares(field));
        guess
    }
    /// Apply proposals only through declared destinations; original measurements remain evidence.
    pub fn fill_row(
        &self,
        row: &mut RawMappingRow,
        variable: &kyubi_adapter_contract::discovery::BrowseVariable,
        properties: Option<&kyubi_adapter_contract::discovery::EngineeringProperties>,
    ) {
        self.schema.bind_row(row);
        let naming = self.schema.namer();
        if naming.data().fields.is_empty() {
            return;
        }
        let t = &naming.data().targets;
        // No browse path (a point offered before its source was browsed, a Sparkplug metric
        // without a birth): the levels of its slash-separated address.
        let path: Vec<String> = if variable.path.is_empty() && variable.node.contains('/') {
            split_levels(&variable.node)
        } else {
            variable.path.clone()
        };
        let variable = &kyubi_adapter_contract::discovery::BrowseVariable {
            path,
            ..variable.clone()
        };
        let parts = crate::mapping_suggest::suggest_parts(
            &variable.path,
            self.schema.segment_limit().unwrap_or(usize::MAX),
            naming,
        );
        let mut base = TagGuess::default();
        for (field, part) in &parts {
            base.set(
                field,
                if field == &t.member {
                    &part.segment
                } else {
                    &part.original
                },
            );
        }
        let uom = properties
            .and_then(|p| p.unit.as_ref())
            .map_or_else(String::new, ToString::to_string);
        let parent = variable
            .path
            .len()
            .checked_sub(2)
            .map_or("", |i| variable.path[i].as_str());
        let own = variable.path.last().map_or("", String::as_str);
        let own = crate::mapping_suggest::strip_parent_prefix(own, parent).unwrap_or(own);
        base.set(
            &t.class,
            self.ontology
                .suggest_class(variable.parent_type.as_deref(), parent)
                .unwrap_or_default(),
        );
        base.set(
            &t.property,
            self.ontology
                .suggest_property((!uom.is_empty()).then_some(uom.as_str()), own)
                .unwrap_or_default(),
        );
        let mut guess = self.guess(
            &variable.path,
            &variable.name,
            (!uom.is_empty()).then_some(uom.as_str()),
            base,
        );
        let unit = crate::mapping_ontology::unit_code(
            self.ontology.units(),
            if uom.is_empty() {
                guess.cell(&t.units)
            } else {
                &uom
            },
        )
        .to_owned();
        // No unit given or read: the one unit the dictionary has for the property (frequency
        // is measured in Hz); a property with several units (weight: kg, g, t) gets none.
        let unit = if unit.is_empty() {
            let measures: Vec<&str> = self
                .ontology
                .units()
                .iter()
                .filter(|u| u.measures.as_deref() == Some(guess.cell(&t.property)))
                .map(|u| u.code.as_str())
                .collect();
            match measures.as_slice() {
                [only] if !guess.cell(&t.property).is_empty() => (*only).to_owned(),
                _ => unit,
            }
        } else {
            unit
        };
        guess.set(&t.units, unit);
        for field in &naming.data().fields {
            row.set_cell(&field.name, guess.cell(&field.name).to_owned());
            if field.record {
                row.record_guess(&field.name);
            }
        }
        if let Some(why) = guess.ignore_reason {
            row.reason = format!("{}{why}", naming.data().wording.exclusion_prefix);
        }
        if let Some(range) = properties.and_then(|p| p.range) {
            if self.schema.column(col::MIN, None).is_some() {
                row.min = range.min().to_string();
            }
            if self.schema.column(col::MAX, None).is_some() {
                row.max = range.max().to_string();
            }
        }
    }
}
impl RawMappingRow {
    /// Remembers the current text of the `columns` as guesses, so a later reader can tell a guess
    /// from something a person typed: a cell is still a guess while it holds what was recorded.
    pub fn record_guesses(&mut self, columns: &[&str]) {
        let mut pairs: Vec<String> = Vec::new();
        for name in columns {
            let value = self.cell(name).to_owned();
            if !value.is_empty() && !value.contains([';', '=']) {
                pairs.push(format!("{name}={value}"));
            }
        }
        self.guessed = pairs.join(";");
    }

    /// Remembers the current text of one `column` as a guess, keeping the other recorded guesses.
    pub fn record_guess(&mut self, column: &str) {
        let value = self.cell(column).to_owned();
        if value.is_empty() || value.contains([';', '=']) {
            return;
        }
        let mut pairs: Vec<String> = self
            .guessed
            .split(';')
            .filter(|pair| {
                !pair.is_empty() && pair.split_once('=').is_none_or(|(name, _)| name != column)
            })
            .map(str::to_owned)
            .collect();
        pairs.push(format!("{column}={value}"));
        self.guessed = pairs.join(";");
    }

    /// Whether the cell of `column` is still a guess: the export wrote it and nobody changed it.
    pub fn is_guess(&self, column: &str) -> bool {
        let value = self.cell(column);
        !value.is_empty()
            && self.guessed.split(';').any(|pair| {
                pair.split_once('=')
                    .is_some_and(|(name, guessed)| name == column && guessed == value)
            })
    }
}

/// A naming rule proposed by consistent reviewed corrections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleProposal {
    /// The rule to add.
    pub rule: SiteRule,
    /// How many corrected rows follow it.
    pub rows: usize,
}

/// How many corrected rows make a pattern.
pub const PATTERN_MIN_ROWS: usize = 5;

/// Propose only declared destinations from consistent confirmed corrections.
pub fn propose_rules(
    rows: &[RawMappingRow],
    existing: &[SiteRule],
    schema: &MappingSchema,
) -> Vec<RuleProposal> {
    type Key = (String, String);
    // (column, value) -> word -> rows; and (column, word) -> distinct values.
    let mut counts: BTreeMap<Key, BTreeMap<String, usize>> = BTreeMap::new();
    let mut values_of_word: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    // word -> pre-filled, confirmed rows that contain it, corrected or not.
    let mut rows_with_word: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        if MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed)
            || row.guessed.is_empty()
        {
            continue;
        }
        let tag = row.source_name();
        let mut tokens: Vec<String> = split_tag(tag)
            .into_iter()
            .map(|t| t.to_lowercase())
            .filter(|t| t.len() >= 2 && !t.chars().all(|c| c.is_ascii_digit()))
            .collect();
        tokens.sort();
        tokens.dedup();
        for token in &tokens {
            *rows_with_word.entry(token.clone()).or_insert(0) += 1;
        }
        for field in schema
            .namer()
            .data()
            .fields
            .iter()
            .filter(|field| field.propose)
        {
            let column = &field.name;
            let key = column;
            let value = row.cell(column);
            if value.is_empty() || row.is_guess(column) {
                continue;
            }
            for token in &tokens {
                *counts
                    .entry((key.to_owned(), value.to_owned()))
                    .or_default()
                    .entry(token.clone())
                    .or_insert(0) += 1;
                let values = values_of_word
                    .entry((key.to_owned(), token.clone()))
                    .or_default();
                if !values.iter().any(|v| v == value) {
                    values.push(value.to_owned());
                }
            }
        }
    }
    let mut proposals = Vec::new();
    for ((column, value), words) in &counts {
        // The word most rows share; the longer word on a tie.
        let best = words
            .iter()
            .filter(|(word, n)| {
                **n >= PATTERN_MIN_ROWS
                    && **n * 5 >= rows_with_word.get(*word).copied().unwrap_or(usize::MAX) * 4
                    && values_of_word
                        .get(&(column.clone(), (*word).clone()))
                        .is_some_and(|v| v.len() == 1)
            })
            .max_by_key(|(word, n)| (**n, word.len()));
        let Some((word, rows)) = best else { continue };
        let Some(field) = schema
            .namer()
            .data()
            .fields
            .iter()
            .find(|field| &field.name == column)
        else {
            continue;
        };
        let Some(label) = &field.rule_kind else {
            continue;
        };
        let means = RuleMeans::new(column, label, value.clone());
        let rule = SiteRule {
            contains: word.clone(),
            means,
        };
        let known = existing
            .iter()
            .any(|r| r.contains.eq_ignore_ascii_case(word) && r.means.kind() == rule.means.kind());
        if !known {
            proposals.push(RuleProposal { rule, rows: *rows });
        }
    }
    proposals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ontology() -> Ontology {
        crate::mapping_ontology::fixture::ontology()
    }

    fn guess_with(
        rules: &[SiteRule],
        known: &Known,
        names: &[&str],
        uom: Option<&str>,
    ) -> TagGuess {
        let ontology = ontology();
        let address = names.join(".");
        Prefill::new(&ontology, rules, known, &crate::test_schema::schema()).guess(
            names,
            &address,
            uom,
            TagGuess::default(),
        )
    }

    fn guess(names: &[&str]) -> TagGuess {
        guess_with(&[], &Known::default(), names, None)
    }

    #[test]
    fn a_tag_is_split_on_the_four_separators() {
        assert_eq!(
            split_tag("TK-201/LT_01.PV"),
            ["TK", "201", "LT", "01", "PV"]
        );
        assert!(split_tag("--//").is_empty());
    }

    #[test]
    fn isa_letter_codes_give_what_is_measured() {
        for (tag, measure) in [
            ("LT-201", "level"),
            ("TT-201", "temperature"),
            ("FT-110", "flow"),
            ("PT-300", "pressure"),
            ("FIC201", "flow"),
            ("PSH-12", "pressure"),
        ] {
            let g = guess(&["Plant", tag]);
            assert_eq!(g.cell("signal_property"), measure, "{tag}");
            assert!(!g.cell("instrument_tag").is_empty(), "{tag}");
        }
        assert_eq!(guess(&["LT-201"]).cell("instrument_tag"), "LT-201");
        assert_eq!(guess(&["LT201"]).cell("instrument_tag"), "LT201");
        assert_eq!(guess(&["LT-201"]).cell("signal"), "level");
    }

    #[test]
    fn ordinary_words_are_not_instrument_tags() {
        for word in ["Level", "TEMP", "FLOW", "TANK", "PUMP", "Batch"] {
            assert_eq!(guess(&[word]).cell("instrument_tag"), "", "{word}");
        }
    }

    #[test]
    fn equipment_codes_give_name_and_class() {
        let g = guess(&["TK-201", "Level"]);
        assert_eq!(
            (g.cell("equipment"), g.cell("equipment_class")),
            ("TK-201", "tank")
        );
        let g = guess(&["P205_Speed"]);
        assert_eq!(
            (g.cell("equipment"), g.cell("equipment_class")),
            ("P-205", "pump")
        );
        let g = guess(&["R_103_Temp"]);
        assert_eq!(
            (g.cell("equipment"), g.cell("equipment_class")),
            ("R-103", "reactor")
        );
        assert_eq!(guess(&["Level"]).cell("equipment"), "");
    }

    #[test]
    fn unit_and_area_names_and_ontology_words() {
        let g = guess(&["Zone B", "U200", "TK201", "Level"]);
        assert_eq!((g.cell("area"), g.cell("unit")), ("Zone B", "U200"));
        assert_eq!(g.cell("signal_property"), "level");
        assert_eq!(guess(&["X", "Temp"]).cell("signal_property"), "temperature");
        assert_eq!(guess(&["X", "FlowRate"]).cell("signal_property"), "flow");
    }

    #[test]
    fn the_servers_unit_gives_what_is_measured() {
        let g = guess_with(&[], &Known::default(), &["Thing"], Some("bar"));
        assert_eq!(g.cell("signal_property"), "pressure");
    }

    #[test]
    fn batch_words_give_a_batch_role() {
        for (name, role) in [
            ("BatchId", "batch_id".to_owned()),
            ("Batch_No", "batch_id".to_owned()),
            ("CurrentPhase", "phase".to_owned()),
            ("Recipe-Name", "recipe".to_owned()),
        ] {
            assert_eq!(
                guess(&["U200", name])
                    .cells
                    .get("batch_role")
                    .map(String::as_str),
                Some(role.as_str()),
                "{name}"
            );
        }
        assert_eq!(
            guess(&["TK-201", "Level"])
                .cells
                .get("batch_role")
                .map(String::as_str),
            None
        );
    }

    #[test]
    fn nothing_is_invented_when_unsure() {
        assert_eq!(
            guess(&["Foo", "Bar"]),
            TagGuess::default().with_cells([("signal", "bar".into())])
        );
    }

    #[test]
    fn confirmed_rows_place_new_tags_next_to_known_equipment() {
        let rows = [RawMappingRow {
            equipment: "tk-201".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        }
        .with_cells([("unit", "u200".into()), ("area", "salts".into())])];
        let known = Known::from_rows(&rows, &crate::test_schema::schema());
        let g = guess_with(&[], &known, &["TK-201", "Temp"], None);
        assert_eq!((g.cell("area"), g.cell("unit")), ("salts", "u200"));
        // A suggested row teaches nothing.
        let mut suggested = rows.clone();
        suggested[0].status = "suggested".into();
        assert_eq!(
            Known::from_rows(&suggested, &crate::test_schema::schema()),
            Known::default()
        );
    }

    #[test]
    fn site_rules_beat_the_built_in_guesses() {
        let rules = [
            SiteRule {
                contains: "tk".into(),
                means: RuleMeans::new("equipment_class", "equipment class", "vessel".into()),
            },
            SiteRule {
                contains: "SALZ".into(),
                means: RuleMeans::new("area", "area", "salts".into()),
            },
        ];
        let g = guess_with(
            &rules,
            &Known::default(),
            &["Salz", "TK-201", "Level"],
            None,
        );
        assert_eq!(g.cell("equipment_class"), "vessel");
        assert_eq!(g.cell("area"), "salts");
    }

    #[test]
    fn a_guess_is_a_guess_only_while_unchanged() {
        let mut row = RawMappingRow {
            ..RawMappingRow::default()
        }
        .with_cells([("area", "salts".into()), ("unit", "u200".into())]);
        row.record_guesses(&["area", "unit", col::EQUIPMENT]);
        assert!(row.is_guess("area") && row.is_guess("unit"));
        assert!(!row.is_guess(col::EQUIPMENT), "blank is nothing to show");
        row.set_cell("unit", "u300".into());
        assert!(row.is_guess("area") && !row.is_guess("unit"));
    }

    fn corrected(address: &str, class: &str) -> RawMappingRow {
        let mut row = RawMappingRow {
            address: format!("nsu=x;s={address}"),
            tag_name: address.into(),
            equipment_class: "tank".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        row.record_guesses(&[col::EQUIPMENT_CLASS]);
        row.set_cell("equipment_class", class.into());
        row
    }

    #[test]
    fn five_corrections_that_follow_a_word_propose_a_site_rule() {
        let mut rows: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        // Other tanks keep their guess, so a word they share ("level") is not the pattern.
        rows.extend((1..=5).map(|n| corrected(&format!("Other.T{n}.Level"), "tank")));
        let proposals = propose_rules(&rows, &[], &crate::test_schema::schema());
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        assert_eq!(proposals[0].rows, 5);
        assert_eq!(proposals[0].rule.contains, "salz");
        assert_eq!(
            proposals[0].rule.means,
            RuleMeans::new("equipment_class", "equipment class", "vessel".into())
        );
        // Four are not a pattern.
        assert!(propose_rules(&rows[..4], &[], &crate::test_schema::schema()).is_empty());
        // A rule that is already there is not proposed again.
        assert!(
            propose_rules(
                &rows,
                &[proposals[0].rule.clone()],
                &crate::test_schema::schema()
            )
            .is_empty()
        );
    }

    #[test]
    fn a_word_with_mixed_corrections_or_unconfirmed_rows_proposes_nothing() {
        let mut rows: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        rows[0].set_cell("equipment_class", "reactor".into());
        assert!(propose_rules(&rows, &[], &crate::test_schema::schema()).is_empty());
        let mut unconfirmed: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        for r in &mut unconfirmed {
            r.status = "suggested".into();
        }
        assert!(propose_rules(&unconfirmed, &[], &crate::test_schema::schema()).is_empty());
        // A row the export never pre-filled has nothing to be corrected against.
        let mut plain: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        for r in &mut plain {
            r.guessed.clear();
        }
        assert!(propose_rules(&plain, &[], &crate::test_schema::schema()).is_empty());
    }
}
