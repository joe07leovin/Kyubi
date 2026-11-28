//! Admit the selected pack's base labels before compiling its legacy word index.
use super::{ConceptGroup, Pack, Word, valid};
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
    #[serde(default)]
    equipment_classes: Vec<Label>,
    #[serde(default)]
    signal_properties: Vec<Label>,
    #[serde(default)]
    units: Vec<UnitLabel>,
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
        if word.name != label.label {
            word.synonyms.push(label.label);
        }
        word.synonyms.extend(label.synonyms);
    }
    Ok(())
}

pub(super) fn apply(
    root: &Path,
    pack: &mut Pack,
    remaining: &mut usize,
    catalog: &mut Wordings,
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
        let rows = catalog.entry(language.language).or_default();
        let mut seen = std::collections::BTreeSet::new();
        let mut record =
            |group, id, label: &str, synonyms: &[String], provenance: &[WordingSource]| {
                if !seen.insert(id) || !valid(label) || !synonyms.iter().all(|s| valid(s)) {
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
                &label.provenance,
            )?;
            if base {
                unit.display = label.display;
            }
        }
    }
    if !found_base {
        return Err(format!("missing base language {tag}"));
    }
    Ok(())
}
