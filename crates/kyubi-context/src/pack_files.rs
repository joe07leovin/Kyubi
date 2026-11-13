//! One bounded regular-file discovery mechanism for data-pack consumers.
use std::{io::Read, num::NonZeroUsize, path::Path};
pub(crate) fn read(
    directory: &Path,
    limit: NonZeroUsize,
    kind: &str,
) -> Result<Vec<String>, String> {
    Ok(documents(directory, limit, kind)?
        .into_iter()
        .map(|(_, text)| text)
        .collect())
}
pub(crate) fn documents(
    directory: &Path,
    limit: NonZeroUsize,
    kind: &str,
) -> Result<Vec<(std::path::PathBuf, String)>, String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|_| format!("cannot read {kind} directory"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("cannot list {kind} directory"))?;
    entries.sort_by_key(|entry| entry.file_name());
    let mut remaining = limit.get();
    let mut texts = Vec::new();
    for entry in entries {
        if entry.path().extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        if !entry
            .file_type()
            .map_err(|_| format!("cannot inspect {kind} file"))?
            .is_file()
        {
            return Err(format!("{kind} files must be regular files"));
        }
        let mut text = String::new();
        std::fs::File::open(entry.path())
            .map_err(|_| format!("cannot open {kind} file"))?
            .take((remaining as u64).saturating_add(1))
            .read_to_string(&mut text)
            .map_err(|_| format!("cannot read {kind} file"))?;
        remaining = remaining
            .checked_sub(text.len())
            .ok_or_else(|| format!("{kind} byte budget exceeded"))?;
        texts.push((entry.path(), text));
    }
    Ok(texts)
}
