//! One bounded regular-file discovery mechanism for data-pack consumers.
use std::{num::NonZeroUsize, path::Path};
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
/// Discover bounded UTF-8 TOML documents using the shared regular-file reader.
pub fn documents(
    directory: &Path,
    limit: NonZeroUsize,
    kind: &str,
) -> Result<Vec<(std::path::PathBuf, String)>, String> {
    files(directory, &["toml"], limit, limit, kind)?
        .into_iter()
        .map(|(path, bytes)| {
            Ok((
                path,
                String::from_utf8(bytes)
                    .map_err(|_| format!("cannot read {kind} file as UTF-8"))?,
            ))
        })
        .collect()
}
/// Sorted, bounded regular-file discovery used by data packs and source folders.
/// An empty extension list selects nothing; symlinks are never followed.
pub fn files(
    directory: &Path,
    extensions: &[&str],
    limit: NonZeroUsize,
    count: NonZeroUsize,
    kind: &str,
) -> Result<Vec<(std::path::PathBuf, Vec<u8>)>, String> {
    let mut entries = Vec::new();
    for entry in
        std::fs::read_dir(directory).map_err(|_| format!("cannot read {kind} directory"))?
    {
        if entries.len() >= count.get() {
            return Err(format!("{kind} directory entry budget exceeded"));
        }
        entries.push(entry.map_err(|_| format!("cannot list {kind} directory"))?);
    }
    entries.sort_by_key(|entry| entry.file_name());
    let mut remaining = limit.get();
    let mut texts = Vec::new();
    for entry in entries {
        if !entry
            .path()
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|extension| extensions.contains(&extension))
        {
            continue;
        }
        if !entry
            .file_type()
            .map_err(|_| format!("cannot inspect {kind} file"))?
            .is_file()
        {
            return Err(format!("{kind} files must be regular files"));
        }
        let budget = NonZeroUsize::new(remaining).unwrap_or(NonZeroUsize::MIN);
        let text = kyubi_fs::read_bounded(&entry.path(), budget)
            .map_err(|_| format!("cannot read {kind} file within its byte budget"))?;
        remaining = remaining
            .checked_sub(text.len())
            .ok_or_else(|| format!("{kind} byte budget exceeded"))?;
        texts.push((entry.path(), text));
    }
    Ok(texts)
}
