//! Admit the selected pack's base labels before compiling its legacy word index.
use super::{ConceptGroup, Pack, Word};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Language {
    language: String,
    dictionary: String,
    fold: Option<crate::Fold>,
    #[serde(default)]
    equipment_classes: Vec<Label>,
    #[serde(default)]
    signal_properties: Vec<Label>,
    #[serde(default)]
    units: Vec<UnitLabel>,
    #[serde(default)]
    link_kinds: Vec<LinkLabel>,
}
#[derive(Deserialize)]
struct LinkLabel {
    id: NonZeroU32,
    label: String,
    back: String,
    #[serde(default)]
    provenance: Vec<WordingSource>,
}
#[derive(Deserialize)]
struct Label {
    id: NonZeroU32,
    label: String,
    #[serde(default)]
    synonyms: Vec<String>,
    #[serde(default)]
    provenance: Vec<WordingSource>,
}
#[derive(Deserialize)]
struct UnitLabel {
    id: NonZeroU32,
    display: String,
    #[serde(default)]
    provenance: Vec<WordingSource>,
}

/// Attribution accompanying a wording in a selected language file.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WordingSource {
    /// Source publication.
    pub source: String,
    /// Identifier within the source.
    pub source_id: String,
    /// Published source version, if supplied.
    pub version: Option<String>,
    /// Licence as shipped.
    pub licence: String,
}

/// One wording in its exact language, before any display fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wording {
    /// Concept namespace.
    pub group: ConceptGroup,
    /// Display text.
    pub label: String,
    /// Additional forms from the file.
    pub synonyms: Vec<String>,
    /// How a link kind reads from its other end ("fed by"); absent for every other concept.
    pub back: Option<String>,
    /// The dictionary declares this language as its base.
    pub base: bool,
    /// Sources carried with this wording.
    pub provenance: Vec<WordingSource>,
}

pub(super) type Wordings = BTreeMap<String, BTreeMap<NonZeroU32, Wording>>;

fn file(root: &Path, folder: &str, tag: &str) -> Result<PathBuf, String> {
    if !tag
        .split('-')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(format!("invalid base language tag {tag:?}"));
    }
    let mut path = root.to_owned();
    for part in folder.split('/') {
        if part.is_empty()
            || matches!(part, "." | "..")
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(format!("invalid language folder {folder:?}"));
        }
        path.push(part);
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
            return Err(format!(
                "expected a language directory at {}",
                path.display()
            ));
        }
    }
    path.push(format!("{tag}.toml"));
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
        return Err(format!(
            "expected a regular language file at {}",
            path.display()
        ));
    }
    Ok(path)
}

fn valid(text: &str) -> bool {
    super::valid(text) && !kyubi_context_contract::wording_controlled(text)
}

fn apply_words(words: &mut [Word], labels: Vec<Label>) -> Result<(), String> {
    let mut pending: BTreeMap<_, _> = words
        .iter_mut()
        .filter_map(|word| Some((word.id?, word)))
        .collect();
    for label in labels {
        let word = pending
            .remove(&label.id)
            .ok_or_else(|| format!("unknown or repeated language ID {}", label.id))?;
        if !valid(&label.label) {
            return Err(format!("invalid label for ID {}", label.id));
        }
        // Display wording is kept in the language catalog. Only explicit synonyms
        // belong to the ontology's naming index.
        word.synonyms.extend(label.synonyms);
    }
    Ok(())
}

pub(super) fn apply(
    root: &Path,
    pack: &mut Pack,
    remaining: &mut usize,
    catalog: &mut Wordings,
    folds: &mut BTreeMap<String, crate::Fold>,
) -> Result<(), String> {
    let (folder, tag) = match (&pack.language_folder, &pack.base_language) {
        (None, None) => return Ok(()),
        (Some(folder), Some(tag)) => (folder, tag),
        _ => return Err("declare both language_folder and base_language".into()),
    };
    file(root, folder, tag)?;
    let limit = NonZeroUsize::new(*remaining).ok_or("dictionary byte budget exceeded")?;
    let documents = crate::pack_files::documents(&root.join(folder), limit, "language")?;
    let mut found_base = false;
    for (path, text) in documents {
        *remaining -= text.len();
        let language: Language =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if language.dictionary != pack.id
            || path.file_stem().and_then(|s| s.to_str()) != Some(&language.language)
        {
            return Err(format!(
                "{}: mismatched language tag or dictionary",
                path.display()
            ));
        }
        let base = language.language == *tag;
        found_base |= base;
        // Without its spelling rule a language's words cannot be compared: the file is refused,
        // never loaded with one word, one meaning (check 1), its index and the signing check off.
        let profile = language.fold.ok_or_else(|| {
            format!(
                "{}: no [fold] table: a language file says how its words compare (case, strip_marks, replace, separators)",
                path.display()
            )
        })?;
        if profile
            .replace
            .iter()
            .flat_map(|(from, to)| [from, to])
            .chain(&profile.separators)
            .any(|text| kyubi_context_contract::wording_controlled(text))
        {
            return Err(format!(
                "{}: control character in fold profile",
                path.display()
            ));
        }
        let profile = profile
            .prepared()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        folds.insert(language.language.clone(), profile);
        let rows = catalog.entry(language.language).or_default();
        let mixes = crate::ScriptMixes::shipped()?;
        let mut seen = std::collections::BTreeSet::new();
        let mut record = |group: ConceptGroup,
                          id,
                          label: &str,
                          synonyms: &[String],
                          back: Option<&str>,
                          provenance: &[WordingSource]| {
            // A word that names a meaning is in one writing system (mixed only as Japanese,
            // Chinese or Korean are written): a look-alike letter from another script is refused.
            let word = |text: &str| {
                valid(text) && !(group.named_by_words() && mixes.mixed(text))
            };
            if !seen.insert(id)
                || !word(label)
                || !synonyms.iter().all(|s| word(s))
                || back.is_some_and(|b| !valid(b))
            {
                return Err(format!(
                    "{}: repeated ID or invalid wording for {id}",
                    path.display()
                ));
            }
            rows.insert(
                id,
                Wording {
                    group,
                    label: label.to_owned(),
                    synonyms: synonyms.to_vec(),
                    back: back.map(str::to_owned),
                    base,
                    provenance: provenance.to_vec(),
                },
            );
            Ok(())
        };
        for (group, words, labels) in [
            (
                ConceptGroup::EquipmentClass,
                &mut pack.equipment_classes,
                language.equipment_classes,
            ),
            (
                ConceptGroup::SignalProperty,
                &mut pack.signal_properties,
                language.signal_properties,
            ),
        ] {
            let ids: std::collections::BTreeSet<_> =
                words.iter().filter_map(|word| word.id).collect();
            for label in &labels {
                if !ids.contains(&label.id) {
                    return Err(format!(
                        "{}: unknown language ID {}",
                        path.display(),
                        label.id
                    ));
                }
                record(
                    group,
                    label.id,
                    &label.label,
                    &label.synonyms,
                    None,
                    &label.provenance,
                )?;
            }
            if base {
                apply_words(words, labels)?;
            }
        }
        let mut units: BTreeMap<_, _> = pack
            .units
            .iter_mut()
            .filter_map(|unit| Some((unit.id?, unit)))
            .collect();
        for label in language.units {
            let unit = units.remove(&label.id).ok_or_else(|| {
                format!(
                    "{}: unknown or repeated unit ID {}",
                    path.display(),
                    label.id
                )
            })?;
            record(
                ConceptGroup::Unit,
                label.id,
                &label.display,
                &[],
                None,
                &label.provenance,
            )?;
            if base {
                unit.display = label.display;
            }
        }
        let links: std::collections::BTreeSet<_> =
            pack.link_kinds.iter().filter_map(|link| link.id).collect();
        for label in language.link_kinds {
            if !links.contains(&label.id) {
                return Err(format!(
                    "{}: unknown link kind ID {}",
                    path.display(),
                    label.id
                ));
            }
            record(
                ConceptGroup::LinkKind,
                label.id,
                &label.label,
                &[],
                Some(&label.back),
                &label.provenance,
            )?;
        }
    }
    if !found_base {
        return Err(format!("missing base language {tag}"));
    }
    Ok(())
}
