//! Selected, bounded dictionary packs. Spoken grammar and semantic words are data.
mod base_language;
pub use crate::dictionary_ids::{ConceptGroup, ConceptIds};
use crate::mapping_ontology::{Ontology, Term, Unit};
pub use base_language::{Wording, WordingSource};
use kyubi_context_contract::context::{
    ContextResolver, Expectation, ExpectationEffect, ExpectedSignal, Knowledge, PointMeaning,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU32, NonZeroUsize},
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
    id: Option<NonZeroU32>,
    semantic_role: Option<String>,
    name: String,
    description: String,
    #[serde(default)]
    synonyms: Vec<String>,
    isa_letter: Option<char>,
    /// A measure that names what sort of signal it is, not what it measures.
    #[serde(default)]
    generic: bool,
    /// Links by number (docs/designs/thesaurus.md): the broader meaning, and the measures and
    /// parts this kind has. Read through the pack's own grammar by the one sentence compiler.
    #[serde(default)]
    broader: Option<NonZeroU32>,
    #[serde(default)]
    must_have: Vec<NonZeroU32>,
    #[serde(default)]
    can_have: Vec<NonZeroU32>,
    #[serde(default)]
    cannot_have: Vec<NonZeroU32>,
    #[serde(default)]
    parts: Vec<NonZeroU32>,
    #[serde(default)]
    advisory: Advisory,
}
/// Hints from public sources, by number: used only where no signed link says otherwise.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Advisory {
    broader: Option<NonZeroU32>,
    parts: Vec<NonZeroU32>,
    can_have: Vec<NonZeroU32>,
}
/// A kind of link between two things. Its wording, both ways, is in the language files.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkWord {
    id: Option<NonZeroU32>,
    name: String,
    description: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    id: Option<NonZeroU32>,
    code: String,
    display: String,
    measures: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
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
    representation_folder: Option<String>,
    language_folder: Option<String>,
    base_language: Option<String>,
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
    link_kinds: Vec<LinkWord>,
    #[serde(default)]
    sorts: Vec<String>,
    #[serde(default)]
    sentences: Vec<String>,
    #[serde(default)]
    draft: bool,
}
/// Where an accepted word came from. When two meanings of one group want the same word in one
/// language, the site's signed word is taken and the shipped one is not, whatever their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WordSource {
    /// Signed by the site.
    Signed,
    /// Shipped in a language file.
    Shipped,
}

/// Folded word to the meanings it names, for one language (docs/designs/thesaurus.md: one index
/// per language; a word naming meanings in two groups holds both).
type WordIndex = BTreeMap<String, BTreeSet<NonZeroU32>>;

/// The one clash test (check 1): the other meaning of `id`'s group that `key` already names.
fn holder(ids: &ConceptIds, index: &WordIndex, key: &str, id: NonZeroU32) -> Option<NonZeroU32> {
    let group = ids.group(id)?;
    index
        .get(key)?
        .iter()
        .copied()
        .find(|&other| other != id && ids.group(other) == Some(group))
}

/// The one index build: each meaning's spellings, folded by `rules`, added in the order given. A
/// spelling another meaning of the same group already holds is not added; each such one is
/// returned as (spelling, holder, meaning not given it).
fn index_words<'a, S>(
    ids: &ConceptIds,
    rules: &crate::Fold,
    index: &mut WordIndex,
    rows: impl IntoIterator<Item = (NonZeroU32, S)>,
) -> Vec<(String, NonZeroU32, NonZeroU32)>
where
    S: IntoIterator<Item = &'a String>,
{
    let mut refused = Vec::new();
    for (id, spellings) in rows {
        for spelling in spellings {
            let key = crate::fold(spelling, rules);
            if key.is_empty() {
                continue;
            }
            if let Some(other) = holder(ids, index, &key, id) {
                refused.push((spelling.clone(), other, id));
                continue;
            }
            index.entry(key).or_default().insert(id);
        }
    }
    refused
}

/// Captured dictionary, including descriptions for presentation. Never implicitly selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dictionary {
    /// Permanent numeric identities declared by the selected packs.
    pub concept_ids: ConceptIds,
    wordings: base_language::Wordings,
    folds: BTreeMap<String, crate::Fold>,
    /// Accepted words per language: the base files' at load, then what the site signed.
    names_by_language: BTreeMap<String, WordIndex>,
    /// Every word of each language's files, accepted or not: how a pack's sentences, written in
    /// its own language, name meanings.
    file_words: BTreeMap<String, WordIndex>,
    active_labels: BTreeMap<String, BTreeMap<NonZeroU32, String>>,
    /// Selected wording directories contributing to the captured dictionary.
    pub language_folders: BTreeSet<std::path::PathBuf>,
    /// Representation data from the last selected layer that declares a folder.
    pub representation_folder: Option<std::path::PathBuf>,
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
    /// The writing systems one word may mix (`config/script-mixes.toml`).
    script_mixes: crate::ScriptMixes,
    /// Which load or change of words this is (see [`Dictionary::revision`]).
    revision: Revision,
}

/// Which dictionary this is: a token made with each dictionary and anew at each change of its
/// words, shared by its clones. A reader that built something from one keeps its revision and
/// knows in one comparison ([`Revision::same`]) that it is still that dictionary. It is not part
/// of what the dictionary says: two loads of the same packs are equal.
#[derive(Clone, Debug)]
pub struct Revision(std::sync::Arc<()>);
impl Revision {
    fn next() -> Self {
        Self(std::sync::Arc::new(()))
    }
    /// Whether `other` is this very revision (held, a token is never given to another).
    pub fn same(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
impl PartialEq for Revision {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Revision {}

impl Default for Dictionary {
    fn default() -> Self {
        Self {
            concept_ids: ConceptIds::default(),
            wordings: BTreeMap::new(),
            folds: BTreeMap::new(),
            names_by_language: BTreeMap::new(),
            file_words: BTreeMap::new(),
            active_labels: BTreeMap::new(),
            language_folders: BTreeSet::new(),
            representation_folder: None,
            id: String::new(),
            version: String::new(),
            ontology: Ontology::new(vec![], vec![], vec![]),
            descriptions: BTreeMap::new(),
            draft: false,
            script_mixes: crate::ScriptMixes::default(),
            revision: Revision::next(),
        }
    }
}
fn valid(value: &str) -> bool {
    !value.trim().is_empty() && value == value.trim() && !value.chars().any(char::is_control)
}
fn fail(source: &str, sentence: &str, reason: &str) -> String {
    format!("{source}: \"{sentence}\": {reason}")
}
/// Wording coverage for one concept namespace in a selected language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordingCoverage {
    /// Concepts registered in this namespace, including those without a wording.
    pub total: usize,
    /// Concepts with active wording in the exact language.
    pub accepted: usize,
    /// Concepts with a proposed wording awaiting a decision.
    pub proposed: usize,
}

impl Dictionary {
    /// Which dictionary this is: made at each load (and each default) and anew at each change of
    /// its accepted words, kept by a clone. The same revision is the same dictionary, so a reader
    /// keys what it built from one by this, never by comparing whole dictionaries. A change made
    /// through a public field is not counted: a loaded dictionary is changed only through its
    /// methods.
    pub fn revision(&self) -> Revision {
        self.revision.clone()
    }

    /// Coverage for each exact tag, without rendering fallbacks or counting synonyms as terms.
    pub fn language_coverage(&self) -> BTreeMap<&str, BTreeMap<ConceptGroup, WordingCoverage>> {
        let mut totals = BTreeMap::<ConceptGroup, WordingCoverage>::new();
        for (_, group, _) in self.concept_ids.after(None) {
            totals.entry(group).or_default().total += 1;
        }
        self.wordings
            .iter()
            .map(|(tag, rows)| {
                let mut groups = totals.clone();
                for row in rows.values() {
                    let coverage = groups.entry(row.group).or_default();
                    if row.base {
                        coverage.accepted += 1;
                    } else {
                        coverage.proposed += 1;
                    }
                }
                (tag.as_str(), groups)
            })
            .collect()
    }

    /// Base wording of a concept in the selected layers, when one was declared.
    pub fn base_wording(&self, id: NonZeroU32) -> Option<&Wording> {
        self.wordings
            .values()
            .filter_map(|rows| rows.get(&id))
            .find(|row| row.base)
    }

    /// The concept a publication's own word names: `source` is the publication as the
    /// dictionary's sources name it (letter case aside) and `written` the end of its identifier
    /// there, from a part boundary on: the last part (`Tank`), which is how a file of that
    /// publication writes a class, or more of it where the last part alone is shared
    /// (`PipingConnection.SourceItem`). None when the dictionary took nothing by that word from
    /// that publication, or took two concepts by it. The answer is the number; no label in any
    /// language takes part.
    pub fn concept_named_by(
        &self,
        source: &str,
        written: &str,
    ) -> Option<(NonZeroU32, ConceptGroup)> {
        if written.is_empty() {
            return None;
        }
        let ends = |id: &str| {
            id.strip_suffix(written)
                .is_some_and(|head| head.is_empty() || head.ends_with(['.', '/', '#']))
        };
        let mut found = None;
        for (id, row) in self.wordings.values().flatten().filter(|(_, row)| row.base) {
            let names = row
                .provenance
                .iter()
                .any(|p| p.source.eq_ignore_ascii_case(source) && ends(&p.source_id));
            if names
                && found
                    .replace((*id, row.group))
                    .is_some_and(|(other, _)| other != *id)
            {
                return None;
            }
        }
        found
    }

    /// The machine type a concept number is in this dictionary, by the name the mapping and
    /// the packs use for it; None when the number is not one of its machine types.
    pub fn equipment_class(&self, concept: u32) -> Option<&str> {
        let (group, name) = self.concept_ids.name(NonZeroU32::new(concept)?)?;
        (group == ConceptGroup::EquipmentClass).then_some(name)
    }

    /// Read the exact tagged wording; an untranslated concept has no row.
    pub fn wording(&self, language: &str, id: NonZeroU32) -> Option<&Wording> {
        self.wordings.get(language)?.get(&id)
    }

    /// Comparison settings for this exact language from the selected dictionaries.
    pub fn fold_rules(&self, language: &str) -> Option<&crate::Fold> {
        self.folds.get(language)
    }

    /// Rebuild naming for an exact language from its currently accepted labels
    /// and synonyms. Review candidates remain separately available via `wording`.
    /// A spelling that would name a second meaning of the same group is not taken (check 1,
    /// docs/designs/thesaurus.md). Signed words are taken before shipped ones, so a signed word
    /// wins its spelling whatever the numbers; each spelling not taken is returned, in plain words.
    pub fn set_accepted_words(
        &mut self,
        language: &str,
        rows: impl IntoIterator<Item = (NonZeroU32, String, Vec<String>, WordSource)>,
    ) -> Vec<String> {
        let mut rows: Vec<_> = rows
            .into_iter()
            .filter(|(id, ..)| self.concept_ids.group(*id).is_some())
            .collect();
        let mut labels = BTreeMap::new();
        for (id, label, ..) in &rows {
            labels.entry(*id).or_insert_with(|| label.clone());
        }
        rows.sort_by_key(|(id, _, _, source)| (*source, *id));
        let mut index = WordIndex::new();
        let refused = match self.folds.get(language) {
            Some(rules) => index_words(
                &self.concept_ids,
                rules,
                &mut index,
                rows.iter()
                    .filter(|(id, ..)| {
                        self.concept_ids
                            .group(*id)
                            .is_some_and(ConceptGroup::named_by_words)
                    })
                    .map(|(id, label, synonyms, _)| (*id, std::iter::once(label).chain(synonyms))),
            ),
            None => Vec::new(),
        };
        self.active_labels.insert(language.to_owned(), labels);
        self.names_by_language.insert(language.to_owned(), index);
        self.revision = Revision::next();
        refused
            .into_iter()
            .map(|(spelling, other, id)| {
                format!("{language}: \"{spelling}\" already names #{other}; not taken for #{id}")
            })
            .collect()
    }

    /// The first spelling of a batch that folds to nothing in `language` (only default-ignorable
    /// code points, white space or separators, as U+3164 HANGUL FILLER): it would name nothing,
    /// so it is refused before a site signs it. None for a language with no fold rules.
    pub fn word_names_nothing(
        &self,
        language: &str,
        batch: &[(NonZeroU32, Vec<String>)],
    ) -> Option<String> {
        let rules = self.fold_rules(language)?;
        batch
            .iter()
            .flat_map(|(_, spellings)| spellings)
            .find(|spelling| crate::folds_to_nothing(spelling, rules))
            .cloned()
    }

    /// Check 1 before a site signs a batch of words: the first spelling that already names
    /// another meaning of its meaning's group in `language` (one the batch does not word anew),
    /// or that the batch itself gives to two meanings of one group, with the other meaning's
    /// number. Each batch row is its meaning's whole new wording.
    pub fn word_taken(
        &self,
        language: &str,
        batch: &[(NonZeroU32, Vec<String>)],
    ) -> Option<(String, NonZeroU32)> {
        let rules = self.fold_rules(language)?;
        // A meaning the batch words anew gives up its current words: a batch may move a word
        // from one meaning to another of its kind.
        let reworded: BTreeSet<NonZeroU32> = batch.iter().map(|(id, _)| *id).collect();
        if let Some(current) = self.names_by_language.get(language) {
            for (id, spellings) in batch {
                for spelling in spellings {
                    let key = crate::fold(spelling, rules);
                    if let Some(other) = holder(&self.concept_ids, current, &key, *id)
                        && !reworded.contains(&other)
                    {
                        return Some((spelling.clone(), other));
                    }
                }
            }
        }
        index_words(
            &self.concept_ids,
            rules,
            &mut WordIndex::new(),
            batch.iter().map(|(id, spellings)| (*id, spellings)),
        )
        .into_iter()
        .next()
        .map(|(spelling, other, _)| (spelling, other))
    }

    /// Thesaurus 1c (docs/designs/thesaurus.md): in each row's `equipment_class` and
    /// `signal_property`, a meaning typed in any installed language (an accepted label or
    /// synonym, the key itself, or `#number`) becomes its frozen key. A word that names more than
    /// one meaning of the group is left as typed and said, never guessed; an unknown word is
    /// left for the check to propose.
    pub fn word_keys(&self, rows: &mut [crate::mapping_rules::RawMappingRow]) -> Vec<String> {
        let mut said = Vec::new();
        for row in rows.iter_mut() {
            let at = row.row;
            for (group, cell) in [
                (ConceptGroup::EquipmentClass, &mut row.equipment_class),
                (ConceptGroup::SignalProperty, &mut row.signal_property),
            ] {
                let word = cell.trim();
                if word.is_empty() || self.concept_ids.id(group, word).is_some() {
                    continue;
                }
                let named = |id: NonZeroU32| {
                    self.concept_ids
                        .name(id)
                        .filter(|(g, _)| *g == group)
                        .map(|(_, key)| key.to_owned())
                };
                if let Some(number) = word.strip_prefix('#') {
                    match number
                        .parse()
                        .ok()
                        .and_then(NonZeroU32::new)
                        .and_then(named)
                    {
                        Some(key) => *cell = key,
                        None => {
                            said.push(format!("row {at}: {word} is not a meaning of this kind"))
                        }
                    }
                    continue;
                }
                let found: BTreeSet<NonZeroU32> = self
                    .names_by_language
                    .keys()
                    .filter_map(|tag| self.concepts_for_word(tag, word))
                    .flatten()
                    .copied()
                    .filter(|&id| named(id).is_some())
                    .collect();
                match found.len() {
                    0 => {}
                    1 => {
                        if let Some(key) = found.first().copied().and_then(named) {
                            *cell = key;
                        }
                    }
                    _ => said.push(format!(
                        "row {at}: \"{word}\" names {}: write the one meant (its word or #number)",
                        found
                            .iter()
                            .map(|id| format!("#{id}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
        }
        said
    }

    /// Check 2: words of `language` that name meanings in more than one group, with those
    /// meanings. Allowed; whoever uses such a word asks which meaning, never guesses.
    pub fn ambiguous_words(&self, language: &str) -> Vec<(&str, Vec<NonZeroU32>)> {
        self.names_by_language
            .get(language)
            .into_iter()
            .flatten()
            .filter(|(_, ids)| {
                ids.iter()
                    .filter_map(|&id| self.concept_ids.group(id))
                    .collect::<BTreeSet<_>>()
                    .len()
                    > 1
            })
            .map(|(word, ids)| (word.as_str(), ids.iter().copied().collect()))
            .collect()
    }

    /// Resolve a label in policy order and report which source supplied it.
    /// An untranslated or unaccepted wording leaves the next step eligible.
    pub fn label(
        &self,
        id: NonZeroU32,
        output: Option<&str>,
        site: Option<&str>,
        order: &[kyubi_context_contract::LabelSource],
    ) -> Option<(&str, kyubi_context_contract::LabelSource)> {
        use kyubi_context_contract::LabelSource;
        order.iter().find_map(|&step| {
            let exact = |tag: &str| self.active_labels.get(tag)?.get(&id).map(String::as_str);
            let text = match step {
                LabelSource::Output => output.and_then(exact),
                LabelSource::Site => site.and_then(exact),
                LabelSource::Dictionary => self.base_wording(id).map(|w| w.label.as_str()),
                LabelSource::Alias => self.concept_ids.name(id).map(|(_, alias)| alias),
            }?;
            Some((text, step))
        })
    }

    /// Whether a name part mixes writing systems in a way the selected mixes do not allow.
    pub fn mixed_scripts(&self, word: &str) -> bool {
        self.script_mixes.mixed(word)
    }

    /// Equipment and measure concepts matching a name part in this exact language.
    /// A shared spelling returns all candidates in permanent ID order.
    pub fn concepts_for_word(&self, language: &str, word: &str) -> Option<&BTreeSet<NonZeroU32>> {
        if kyubi_context_contract::wording_controlled(word) {
            return None;
        }
        let rules = self.fold_rules(language)?;
        self.names_by_language
            .get(language)?
            .get(&crate::fold(word, rules))
    }

    /// Look up a source name part in its confirmed language order. Return the
    /// matching tag with every candidate from the first language that matched.
    pub fn source_word<'a, 'b>(
        &'a self,
        languages: &'b [String],
        word: &str,
    ) -> Option<(&'b str, &'a BTreeSet<NonZeroU32>)> {
        languages
            .iter()
            .find_map(|tag| Some((tag.as_str(), self.concepts_for_word(tag, word)?)))
    }

    /// Count matching nonblank name parts per installed language and the total
    /// sampled. One ambiguous word still counts as just one hit for that language.
    /// Counts for different languages may overlap. A caller chooses the sample.
    pub fn language_shares<S: AsRef<str>>(
        &self,
        parts: impl IntoIterator<Item = S>,
    ) -> (usize, BTreeMap<&str, usize>) {
        let mut hits: BTreeMap<_, _> = self.folds.keys().map(|tag| (tag.as_str(), 0)).collect();
        let mut total = 0;
        for part in parts {
            let part = part.as_ref();
            if part.trim().is_empty() {
                continue;
            }
            total += 1;
            for (tag, count) in &mut hits {
                if self.concepts_for_word(tag, part).is_some() {
                    *count += 1;
                }
            }
        }
        (total, hits)
    }

    /// Reuse regular-file discovery and the shared total byte budget. Empty selects nothing.
    pub fn load(directory: &Path, ids: &[String], budget: NonZeroUsize) -> Result<Self, String> {
        if ids.is_empty() {
            return Ok(Self::default());
        }
        let mut catalog = BTreeMap::new();
        let mut remaining = budget.get();
        for (path, text) in crate::pack_files::documents(directory, budget, "dictionary")? {
            remaining -= text.len();
            let source = path.display().to_string();
            let pack: Pack = toml::from_str(&text).map_err(|error| format!("{source}: {error}"))?;
            if !valid(&pack.id)
                || !valid(&pack.version)
                || catalog.insert(pack.id.clone(), (pack, source)).is_some()
            {
                return Err("empty or duplicate dictionary identity/version".into());
            }
        }
        let mut result = Self {
            script_mixes: crate::ScriptMixes::shipped()?,
            ..Self::default()
        };
        let mut selected = BTreeSet::new();
        for id in ids {
            let (pack, source) = catalog
                .get_mut(id)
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
            if let Some(folder) = &pack.representation_folder {
                if folder.is_empty()
                    || !folder.split('/').all(|segment| {
                        !segment.is_empty()
                            && segment != "."
                            && segment != ".."
                            && segment
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    })
                {
                    return Err(format!("{source}: invalid representation_folder"));
                }
                result.representation_folder = Some(directory.join(folder));
            }
            base_language::apply(
                directory,
                pack,
                &mut remaining,
                &mut result.wordings,
                &mut result.folds,
            )
            .map_err(|e| format!("{source}: {e}"))?;
            if let Some(folder) = &pack.language_folder {
                result.language_folders.insert(directory.join(folder));
            }
            result.apply(pack, source)?;
        }
        // Apply hints only after every selected layer has validated its signed-off sentences.
        for id in ids {
            let (pack, source) = &catalog[id];
            for word in &pack.equipment_classes {
                let name = |id: NonZeroU32| {
                    result
                        .concept_ids
                        .name(id)
                        .map(|(_, name)| name.to_owned())
                        .ok_or_else(|| {
                            format!("{source}: unknown advisory target #{id} on {}", word.name)
                        })
                };
                let hints = &word.advisory;
                let parent = hints.broader.map(name).transpose()?;
                let parts = hints
                    .parts
                    .iter()
                    .map(|&id| name(id))
                    .collect::<Result<Vec<_>, _>>()?;
                let can_have = hints
                    .can_have
                    .iter()
                    .map(|&id| name(id))
                    .collect::<Result<Vec<_>, _>>()?;
                result
                    .ontology
                    .apply_advisory(&word.name, parent, &parts, &can_have, source)?;
            }
        }
        for term in result.ontology.classes() {
            let mut current = Some(term.name.as_str());
            let mut seen = BTreeSet::new();
            while let Some(name) = current {
                if !seen.insert(name) {
                    return Err(format!("advisory hierarchy cycle at {name}"));
                }
                current = result.ontology.parent_of(name);
            }
        }
        Ok(result)
    }

    /// Check 1 (docs/designs/thesaurus.md) over every language file, base or not, and each
    /// language's index of its accepted (base) words, by the one index build: two meanings of one
    /// group sharing a word is refused, naming both. Run once each layer's numbers are
    /// registered, so its sentences already read words through the index.
    fn reindex(&mut self) -> Result<(), String> {
        for (tag, rows) in &self.wordings {
            let rules = self
                .folds
                .get(tag)
                .ok_or_else(|| format!("{tag}: no [fold] table"))?;
            if let Some(word) = rows
                .values()
                .flat_map(|row| std::iter::once(&row.label).chain(&row.synonyms))
                .find(|word| crate::folds_to_nothing(word, rules))
            {
                return Err(format!(
                    "{tag}: the word {word:?} folds to nothing: it would name nothing"
                ));
            }
            let mut index = WordIndex::new();
            let refused = index_words(
                &self.concept_ids,
                rules,
                &mut index,
                rows.iter()
                    .map(|(&id, row)| (id, std::iter::once(&row.label).chain(&row.synonyms))),
            );
            if let Some((word, other, id)) = refused.first() {
                return Err(format!(
                    "{tag}: the word \"{word}\" names both #{other} and #{id}: one word, one meaning per group"
                ));
            }
            index.retain(|_, ids| {
                ids.retain(|id| rows.get(id).is_some_and(|row| row.group.named_by_words()));
                !ids.is_empty()
            });
            let mut accepted = index.clone();
            accepted.retain(|_, ids| {
                ids.retain(|id| rows.get(id).is_some_and(|row| row.base));
                !ids.is_empty()
            });
            self.file_words.insert(tag.clone(), index);
            self.names_by_language.insert(tag.clone(), accepted);
            self.active_labels.insert(
                tag.clone(),
                rows.iter()
                    .filter(|(_, w)| w.base)
                    .map(|(&id, w)| (id, w.label.clone()))
                    .collect(),
            );
        }
        Ok(())
    }
    fn apply(&mut self, pack: &Pack, source: &str) -> Result<(), String> {
        let rules = pack
            .base_language
            .as_deref()
            .and_then(|tag| self.folds.get(tag))
            .cloned()
            .map(std::sync::Arc::new);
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
        for (group, terms, additions) in [
            (
                ConceptGroup::EquipmentClass,
                &mut ontology.classes,
                &pack.equipment_classes,
            ),
            (
                ConceptGroup::SignalProperty,
                &mut ontology.properties,
                &pack.signal_properties,
            ),
        ] {
            for word in additions {
                self.concept_ids
                    .register(group, &word.name, word.id, source)?;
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
                    if let Some(role) = &word.semantic_role {
                        old.semantic_role = Some(role.clone());
                    }
                    old.generic |= word.generic;
                    for synonym in &word.synonyms {
                        if !old.synonyms.contains(synonym) {
                            old.synonyms.push(synonym.clone());
                        }
                    }
                } else {
                    let mut term = Term::new(&word.name).with_synonyms(word.synonyms.clone());
                    term.word_fold.clone_from(&rules);
                    term.semantic_role = word.semantic_role.clone();
                    term.isa_letter = word.isa_letter;
                    term.generic = word.generic;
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
        for link in &pack.link_kinds {
            if !valid(&link.name) || !valid(&link.description) {
                return Err(format!("{source}: invalid link kind"));
            }
            self.concept_ids
                .register(ConceptGroup::LinkKind, &link.name, link.id, source)?;
        }
        for unit in &pack.units {
            self.concept_ids
                .register(ConceptGroup::Unit, &unit.code, unit.id, source)?;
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
        self.reindex().map_err(|e| format!("{source}: {e}"))?;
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
        // Links by number, written in this pack's own grammar and read by the one sentence
        // compiler below: every check and every recorded effect is that of a written sentence.
        let mut numbered = Vec::new();
        for word in pack.equipment_classes.iter().chain(&pack.signal_properties) {
            for (action, targets) in [
                (
                    Action::Parent,
                    word.broader.iter().copied().collect::<Vec<_>>(),
                ),
                (Action::Required, word.must_have.clone()),
                (Action::Allowed, word.can_have.clone()),
                (Action::Forbidden, word.cannot_have.clone()),
                (Action::Part, word.parts.clone()),
            ] {
                if targets.is_empty() {
                    continue;
                }
                let verb = grammar
                    .verbs
                    .iter()
                    .find(|v| v.action == action)
                    .ok_or_else(|| format!("{source}: the grammar has no verb for {action:?}"))?;
                for target in targets {
                    let (_, name) = self.concept_ids.name(target).ok_or_else(|| {
                        format!("{source}: {} links to unknown #{target}", word.name)
                    })?;
                    numbered.push(format!("{} {} {name}", word.name, verb.text));
                }
            }
        }
        let language = pack.base_language.as_deref();
        for sentence in numbered.iter().chain(&pack.sentences) {
            self.sentence(sentence, grammar, language, source)?;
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
    /// A sentence's word as a concept's name: the name itself, or (thesaurus step 1b) a label or
    /// synonym of the pack's language, read through that language's index. A word that names a
    /// kind and a measure is refused as ambiguous (the reason is returned), never guessed; any
    /// other word comes back unchanged and is refused as unknown by the caller.
    fn named(&self, language: Option<&str>, word: &str) -> Result<String, String> {
        if self.ontology.has_class(word) || self.ontology.has_property(word) {
            return Ok(word.to_owned());
        }
        let Some(ids) = language.and_then(|tag| {
            self.file_words
                .get(tag)?
                .get(&crate::fold(word, self.fold_rules(tag)?))
        }) else {
            return Ok(word.to_owned());
        };
        let mut keys = ids
            .iter()
            .filter_map(|&id| self.concept_ids.name(id).map(|(_, key)| key));
        match (keys.next(), keys.next()) {
            (Some(key), None) => Ok(key.to_owned()),
            (None, _) => Ok(word.to_owned()),
            (Some(_), Some(_)) => Err(format!(
                "\"{word}\" is ambiguous: it names {}; write the meaning's key",
                ids.iter()
                    .map(|id| format!("#{id}"))
                    .collect::<Vec<_>>()
                    .join(" and ")
            )),
        }
    }
    fn sentence(
        &mut self,
        sentence: &str,
        grammar: &Grammar,
        language: Option<&str>,
        source: &str,
    ) -> Result<(), String> {
        let bad = |reason: &str| fail(source, sentence, reason);
        let (written, rest) = sentence
            .split_once(' ')
            .ok_or_else(|| bad("expected a kind and a verb"))?;
        let kind = self.named(language, written).map_err(|why| bad(&why))?;
        let kind = kind.as_str();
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
        let (what, condition) = match rest.split_once(&format!(" {} ", grammar.condition)) {
            Some((what, c)) => (
                what,
                Some(self.named(language, c).map_err(|why| bad(&why))?),
            ),
            None => (rest, None),
        };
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
        let named_what = self.named(language, what).map_err(|why| bad(&why))?;
        let what = named_what.as_str();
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
            } else if let Some(term) = self.ontology.classes.iter_mut().find(|t| t.name == kind)
                && !term.parts.iter().any(|p| p == what)
            {
                term.parts.push(what.into());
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
            let measure = self.named(language, measure).map_err(|why| bad(&why))?;
            if !self.ontology.has_property(&measure)
                || sort
                    .as_ref()
                    .is_some_and(|s| !self.ontology.sorts.contains(s))
            {
                return Err(bad("unknown measure or sort"));
            }
            signals.push(ExpectedSignal { measure, sort });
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
impl Ontology {
    fn apply_advisory(
        &mut self,
        kind: &str,
        parent: Option<String>,
        parts: &[String],
        can_have: &[String],
        source: &str,
    ) -> Result<(), String> {
        if parent.as_ref().is_some_and(|p| !self.has_class(p))
            || parts.iter().any(|p| !self.has_class(p))
            || can_have.iter().any(|p| !self.has_property(p))
        {
            return Err(format!("{source}: unknown advisory target on {kind}"));
        }
        let term = self
            .classes
            .iter_mut()
            .find(|t| t.name == kind)
            .ok_or_else(|| format!("{source}: unknown advisory kind {kind}"))?;
        if term.parent.is_none() {
            term.parent = parent;
        }
        for (values, extra) in [(&mut term.parts, parts), (&mut term.can_have, can_have)] {
            for value in extra {
                if !values.contains(value) {
                    values.push(value.clone());
                }
            }
        }
        Ok(())
    }

    // Only explicit parent sentences may propagate schema constraints and confirmed expectations.
    fn confirmed_ancestor(&self, kind: &str, ancestor: &str) -> bool {
        let mut current = kind;
        for _ in 0..=self.relations.len() {
            if current == ancestor {
                return true;
            }
            let Some(parent) = self.relations.iter().find(|r| r.0 == current) else {
                break;
            };
            current = &parent.1;
        }
        false
    }
}

impl ContextResolver for Ontology {
    fn relationships(&self, kind: &str) -> Vec<kyubi_context_contract::context::RelationshipRule> {
        self.structural
            .iter()
            .filter(|rule| self.confirmed_ancestor(kind, &rule.kind))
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
                .filter(|rule| self.confirmed_ancestor(kind, &rule.kind))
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
