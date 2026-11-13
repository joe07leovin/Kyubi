//! Explicit, bounded naming data. No selection supplies no heuristics.
use crate::mapping_schema::MappingSchema;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Configuration captured by the composition root, independently of schema selection.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// Folder containing regular TOML files.
    pub directory: Option<PathBuf>,
    /// Explicitly enabled identifiers, in precedence order.
    #[serde(default)]
    pub packs: Vec<String>,
}
/// An algorithm's destinations, all supplied by data rather than column-name checks.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Targets {
    /// Source object's name.
    pub object: String,
    /// Ontology class of that object.
    pub class: String,
    /// Object member's name.
    pub member: String,
    /// Original classification code.
    pub code: String,
    /// Ontology property.
    pub property: String,
    /// Engineering units.
    pub units: String,
    /// Declared context role.
    pub role: String,
}
/// One arbitrary destination's naming strategy.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Field {
    /// Restrict recognition to the point itself, never a parent folder.
    pub local: bool,
    /// Schema column identity.
    pub name: String,
    /// Folder distance from the member; absent means no folder suggestion.
    pub nearest: Option<usize>,
    /// Case-insensitive recognition expressions, matched against the complete text.
    pub patterns: Vec<String>,
    /// Optional field-specific function alphabet, overriding the pack default.
    pub function_letters: Option<String>,
    /// Field-specific character spellings; unspecified characters inherit the pack table.
    pub transliteration: BTreeMap<String, String>,
    /// Operator-visible rule kind, absent when manual rules do not target this field.
    pub rule_kind: Option<String>,
    /// Learn proposals from confirmed corrections.
    pub propose: bool,
    /// Record this value as an unapproved guess.
    pub record: bool,
}
/// A confirmed key's accompanying values, learned together with first-match precedence.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Relation {
    /// Key column.
    pub key: String,
    /// Columns supplied by a known key.
    pub values: Vec<String>,
}
/// Whole-word recognition, in explicit precedence order.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WordValue {
    /// Optional style-specific expression over the original point name.
    pub source_pattern: Option<String>,
    /// Destination column; empty means an explanatory exclusion.
    pub field: String,
    /// Recognized words.
    pub words: Vec<String>,
    /// Proposed value, or exclusion reason.
    pub value: String,
}
/// Operator explanations and classification-code constraints.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wording {
    /// Complete match with original units.
    pub complete: String,
    /// Complete match without original units.
    pub no_units: String,
    /// Missing fields, with a `{fields}` placeholder.
    pub missing: String,
    /// Exclusion suffix, with a `{reason}` placeholder.
    pub excluded: String,
    /// Prefix stored on an exclusion proposal.
    pub exclusion_prefix: String,
}
/// A naming pack; column identities and all recognition vocabulary are data.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pack {
    /// Stable identifier, independent of filename.
    pub id: String,
    /// Destination bindings for shared mechanisms.
    pub targets: Targets,
    /// Arbitrary declared destinations, in stable guess-recording order.
    pub fields: Vec<Field>,
    /// Completeness checks in operator explanation order.
    pub confidence_fields: Vec<String>,
    /// Manual rule kinds in interchange order.
    pub rule_fields: Vec<String>,
    /// Learned relationships, in precedence order.
    pub relations: Vec<Relation>,
    /// Words grouping resources rather than naming objects.
    pub groups: Vec<String>,
    /// Suffixes indicating a grouping folder without digits.
    pub plural_suffixes: Vec<String>,
    /// Whole-word proposed values.
    pub words: Vec<WordValue>,
    /// Whole-word exclusions.
    pub exclusions: Vec<WordValue>,
    /// Unicode character to ASCII spelling.
    pub transliteration: BTreeMap<String, String>,
    /// Permitted function letters after the ontology's leading code letter.
    pub function_letters: String,
    /// Minimum code length.
    pub code_min: usize,
    /// Maximum code length.
    pub code_max: usize,
    /// Maximum object-code prefix length.
    pub object_max: usize,
    /// Maximum alphabetic suffix length after a number.
    pub number_suffix_max: usize,
    /// Explanations associated with this pack's completeness model.
    pub wording: Wording,
}
/// Validated, captured naming data with compiled, bounded matchers.
#[derive(Clone, Debug, Default)]
pub struct Naming {
    /// Resolved data, never implicitly selected.
    pack: Pack,
    patterns: BTreeMap<String, Vec<regex::Regex>>,
    word_matchers: Vec<Option<regex::Regex>>,
}
impl PartialEq for Naming {
    fn eq(&self, other: &Self) -> bool {
        self.pack == other.pack
    }
}
impl Naming {
    /// Immutable captured definitions; mutations require loading and validating a new selection.
    pub fn data(&self) -> &Pack {
        &self.pack
    }
    /// Discover bounded regular files and select explicitly; unknown IDs fail closed.
    pub fn load(directory: &Path, ids: &[String], budget: NonZeroUsize) -> Result<Self, String> {
        let mut catalog = BTreeMap::new();
        for text in crate::pack_files::read(directory, budget, "naming")? {
            let pack: Pack = toml::from_str(&text).map_err(|_| "invalid naming declaration")?;
            if pack.id.is_empty() || catalog.insert(pack.id.clone(), pack).is_some() {
                return Err("empty or duplicate naming identifier".into());
            }
        }
        let mut merged = Pack::default();
        let mut selected = std::collections::BTreeSet::new();
        for id in ids {
            if !selected.insert(id) {
                return Err("duplicate naming selection".into());
            }
            let pack = catalog.get(id).ok_or("unknown naming pack")?;
            if merged.id.is_empty() {
                merged = pack.clone();
                continue;
            }
            for field in &pack.fields {
                if let Some(old) = merged.fields.iter_mut().find(|old| old.name == field.name) {
                    *old = field.clone();
                } else {
                    merged.fields.push(field.clone());
                }
            }
            merged.relations.extend(pack.relations.clone());
            if !pack.confidence_fields.is_empty() {
                merged.confidence_fields.clone_from(&pack.confidence_fields);
            }
            if !pack.rule_fields.is_empty() {
                merged.rule_fields.clone_from(&pack.rule_fields);
            }
            merged.groups.extend(pack.groups.clone());
            merged.plural_suffixes.extend(pack.plural_suffixes.clone());
            let mut words = pack.words.clone();
            words.append(&mut merged.words);
            merged.words = words;
            let mut exclusions = pack.exclusions.clone();
            exclusions.append(&mut merged.exclusions);
            merged.exclusions = exclusions;
            merged.transliteration.extend(pack.transliteration.clone());
            for (target, source) in [
                (&mut merged.targets.object, &pack.targets.object),
                (&mut merged.targets.class, &pack.targets.class),
                (&mut merged.targets.member, &pack.targets.member),
                (&mut merged.targets.code, &pack.targets.code),
                (&mut merged.targets.property, &pack.targets.property),
                (&mut merged.targets.units, &pack.targets.units),
                (&mut merged.targets.role, &pack.targets.role),
            ] {
                if !source.is_empty() {
                    target.clone_from(source);
                }
            }
            if !pack.function_letters.is_empty() {
                merged.function_letters.clone_from(&pack.function_letters);
                merged.code_min = pack.code_min;
                merged.code_max = pack.code_max;
            }
            if pack.object_max > 0 {
                merged.object_max = pack.object_max;
            }
            if pack.number_suffix_max > 0 {
                merged.number_suffix_max = pack.number_suffix_max;
            }
            if pack.wording != Wording::default() {
                merged.wording = pack.wording.clone();
            }
        }
        Self::compile(merged, budget)
    }
    fn compile(pack: Pack, budget: NonZeroUsize) -> Result<Self, String> {
        let mut patterns = BTreeMap::new();
        let matcher_count = pack
            .fields
            .iter()
            .map(|field| field.patterns.len())
            .sum::<usize>()
            .max(1);
        let matcher_budget = (budget.get() / matcher_count).max(1);
        let mut kinds = std::collections::BTreeSet::new();
        for field in &pack.fields {
            if field.name.is_empty()
                || field.name.contains([';', '='])
                || !crate::mapping_schema::semantic_field(&field.name)
                || patterns.contains_key(&field.name)
            {
                return Err("invalid or duplicate naming destination".into());
            }
            if let Some(kind) = &field.rule_kind
                && (kind.trim().is_empty() || !kinds.insert(kind.to_lowercase()))
            {
                return Err("empty or duplicate naming rule kind".into());
            }
            let expressions = field
                .patterns
                .iter()
                .map(|p| {
                    regex::RegexBuilder::new(&format!("^(?:{p})$"))
                        .case_insensitive(true)
                        .size_limit(matcher_budget)
                        .dfa_size_limit(matcher_budget)
                        .build()
                        .map_err(|_| "invalid or excessive naming pattern".to_owned())
                })
                .collect::<Result<Vec<_>, _>>()?;
            patterns.insert(field.name.clone(), expressions);
        }
        let declared = |name: &str| name.is_empty() || patterns.contains_key(name);
        let targets = &pack.targets;
        if [
            &targets.object,
            &targets.class,
            &targets.member,
            &targets.code,
            &targets.property,
            &targets.units,
            &targets.role,
        ]
        .into_iter()
        .any(|name| !declared(name))
            || pack
                .confidence_fields
                .iter()
                .chain(&pack.rule_fields)
                .any(|name| !declared(name) || name.is_empty())
            || pack
                .words
                .iter()
                .chain(&pack.exclusions)
                .any(|word| !declared(&word.field))
            || pack
                .relations
                .iter()
                .any(|r| !declared(&r.key) || r.values.iter().any(|name| !declared(name)))
        {
            return Err("naming reference is not a declared destination".into());
        }
        if pack
            .transliteration
            .keys()
            .chain(
                pack.fields
                    .iter()
                    .flat_map(|field| field.transliteration.keys()),
            )
            .any(|key| key.chars().count() != 1)
        {
            return Err("transliteration keys must be one character".into());
        }
        let word_matchers = pack
            .words
            .iter()
            .map(|word| {
                word.source_pattern
                    .as_ref()
                    .map(|pattern| {
                        regex::RegexBuilder::new(pattern)
                            .case_insensitive(true)
                            .size_limit(matcher_budget)
                            .dfa_size_limit(matcher_budget)
                            .build()
                            .map_err(|_| "invalid or excessive naming word expression".to_owned())
                    })
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            pack,
            patterns,
            word_matchers,
        })
    }
    /// One shared recognition path for whole words and style-qualified words.
    pub fn word(&self, field: &str, tokens: &[String], source: &str) -> Option<&WordValue> {
        tokens
            .iter()
            .find_map(|token| {
                self.pack
                    .words
                    .iter()
                    .zip(&self.word_matchers)
                    .find(|(word, matcher)| {
                        word.field == field
                            && word.words.contains(token)
                            && matcher
                                .as_ref()
                                .is_none_or(|pattern| pattern.is_match(source))
                    })
                    .map(|(word, _)| word)
            })
            .or_else(|| {
                self.pack
                    .words
                    .iter()
                    .zip(&self.word_matchers)
                    .find(|(word, matcher)| {
                        word.field == field
                            && word.words.is_empty()
                            && matcher
                                .as_ref()
                                .is_some_and(|pattern| pattern.is_match(source))
                    })
                    .map(|(word, _)| word)
            })
    }
    /// Keep only fields present in the captured schema; absent optional layers have no guesses.
    pub fn for_schema(&self, schema: &MappingSchema) -> Self {
        let mut naming = self.clone();
        naming
            .pack
            .fields
            .retain(|field| schema.column(&field.name, None).is_some());
        naming
    }
    /// Whether a field is enabled by both selections.
    pub fn declares(&self, name: &str) -> bool {
        !name.is_empty() && self.pack.fields.iter().any(|field| field.name == name)
    }
    /// Recognize one destination's text without an engine-held word list.
    pub fn matches(&self, field: &str, text: &str) -> bool {
        self.patterns.get(field).is_some_and(|patterns| {
            patterns.is_empty() || patterns.iter().any(|pattern| pattern.is_match(text))
        })
    }
    /// Normalize using the central inherited character table.
    pub fn normalize(&self, text: &str, limit: usize) -> Option<String> {
        self.normalize_field("", text, limit)
    }
    /// Normalize one named destination using its overrides and inherited character table.
    pub fn normalize_field(&self, field: &str, text: &str, limit: usize) -> Option<String> {
        let overrides = self
            .pack
            .fields
            .iter()
            .find(|candidate| candidate.name == field)
            .map(|field| &field.transliteration);
        let expanded: String = text
            .chars()
            .map(|character| {
                let key = character.to_string();
                overrides
                    .and_then(|table| table.get(&key))
                    .or_else(|| self.pack.transliteration.get(&key))
                    .cloned()
                    .unwrap_or(key)
            })
            .collect();
        crate::mapping_suggest::suggest_segment_with_limit(&expanded, limit)
    }
}
