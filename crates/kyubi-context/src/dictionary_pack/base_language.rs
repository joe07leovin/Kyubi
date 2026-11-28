//! Admit the selected pack's base labels before compiling its legacy word index.
use super::{Pack, Word, valid};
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
}
#[derive(Deserialize)]
struct UnitLabel {
    id: NonZeroU32,
    display: String,
}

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

pub(super) fn apply(root: &Path, pack: &mut Pack, remaining: &mut usize) -> Result<(), String> {
    let (folder, tag) = match (&pack.language_folder, &pack.base_language) {
        (None, None) => return Ok(()),
        (Some(folder), Some(tag)) => (folder, tag),
        _ => return Err("declare both language_folder and base_language".into()),
    };
    let path = file(root, folder, tag)?;
    let limit = NonZeroUsize::new(*remaining).ok_or("dictionary byte budget exceeded")?;
    let bytes =
        kyubi_fs::read_bounded(&path, limit).map_err(|e| format!("{}: {e}", path.display()))?;
    *remaining -= bytes.len();
    let text = std::str::from_utf8(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let language: Language =
        toml::from_str(text).map_err(|e| format!("{}: {e}", path.display()))?;
    if language.dictionary != pack.id || language.language != *tag {
        return Err(format!(
            "{}: expected language {tag} for dictionary {}",
            path.display(),
            pack.id
        ));
    }
    let admit = || -> Result<(), String> {
        apply_words(&mut pack.equipment_classes, language.equipment_classes)?;
        apply_words(&mut pack.signal_properties, language.signal_properties)?;
        let mut units: BTreeMap<_, _> = pack
            .units
            .iter_mut()
            .filter_map(|unit| Some((unit.id?, unit)))
            .collect();
        for label in language.units {
            let unit = units
                .remove(&label.id)
                .ok_or_else(|| format!("unknown or repeated unit ID {}", label.id))?;
            unit.display = label.display;
        }
        Ok(())
    };
    admit().map_err(|e| format!("{}: {e}", path.display()))
}
