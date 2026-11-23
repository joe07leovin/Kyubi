//! One bounded regular-file discovery mechanism for data-pack consumers.
use std::{num::NonZeroUsize, path::Path};
/// Read every pack a person may write in `directory` (strict YAML `.yaml` / `.yml`, or TOML)
/// into `T`, in name order, through the one strict loader; an error names the file, line and
/// column in plain words.
pub(crate) fn load<T: serde::de::DeserializeOwned>(
    directory: &Path,
    limit: NonZeroUsize,
    kind: &str,
) -> Result<Vec<T>, String> {
    files(directory, &["toml", "yaml", "yml"], limit, limit, kind)?
        .into_iter()
        .map(|(path, bytes)| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("cannot read {kind} file {name} as UTF-8"))?;
            let format = kyubi_strict::Format::of(&path).unwrap_or(kyubi_strict::Format::Toml);
            kyubi_strict::load(&text, format, kyubi_strict::Limits::shipped())
                .map_err(|e| format!("invalid {kind} declaration in {name}: {e}"))
        })
        .collect()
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

#[cfg(test)]
mod strict_tests {
    #![allow(clippy::unwrap_used, reason = "a test fails loudly")]
    use super::*;
    use std::path::PathBuf;

    fn repo(dir: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../context")
            .join(dir)
    }

    /// The shipped packs of `dir`, and the same packs written as strict YAML in a folder of
    /// their own (removed when dropped).
    fn both(dir: &str) -> (PathBuf, tempdir::Dir) {
        let original = repo(dir);
        let copy = tempdir::Dir::new(dir);
        for entry in std::fs::read_dir(&original).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "toml") {
                let text = std::fs::read_to_string(&path).unwrap();
                let node = kyubi_strict::parse(
                    &text,
                    kyubi_strict::Format::Toml,
                    kyubi_strict::Limits::shipped(),
                )
                .unwrap();
                std::fs::write(
                    copy.0
                        .join(path.with_extension("yaml").file_name().unwrap()),
                    kyubi_strict::to_yaml(&node),
                )
                .unwrap();
            }
        }
        (original, copy)
    }

    mod tempdir {
        pub(super) struct Dir(pub(super) std::path::PathBuf);
        impl Dir {
            pub(super) fn new(name: &str) -> Self {
                let path = std::env::temp_dir()
                    .join(format!("kyubi-strict-{}-{name}", std::process::id()));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn same<T: serde::de::DeserializeOwned + std::fmt::Debug>(dir: &str) {
        let limit = NonZeroUsize::new(1 << 22).unwrap();
        let (original, copy) = both(dir);
        let from_toml: Vec<T> = load(&original, limit, dir).unwrap();
        let from_yaml: Vec<T> = load(&copy.0, limit, dir).unwrap();
        assert!(!from_toml.is_empty(), "{dir}");
        assert_eq!(format!("{from_toml:?}"), format!("{from_yaml:?}"), "{dir}");
    }

    #[test]
    fn every_shipped_pack_reads_the_same_from_toml_and_from_strict_yaml() {
        same::<crate::schema_pack::SchemaPack>("schema");
        same::<crate::naming_pack::Pack>("naming");
        same::<crate::behaviour::pattern_pack::Pack>("patterns");
        same::<crate::behaviour::unit_pack::Pack>("units");
    }

    #[test]
    fn a_broken_yaml_pack_is_refused_naming_its_file_line_and_column() {
        let dir = tempdir::Dir::new("broken");
        std::fs::write(dir.0.join("x.yaml"), "id: a\nid: b\n").unwrap();
        let error =
            load::<crate::naming_pack::Pack>(&dir.0, NonZeroUsize::new(4096).unwrap(), "naming")
                .unwrap_err();
        assert_eq!(
            error,
            "invalid naming declaration in x.yaml: line 2, column 1: id is written twice"
        );
        std::fs::write(dir.0.join("x.yaml"), "a: &x 1\n").unwrap();
        assert!(
            load::<crate::naming_pack::Pack>(&dir.0, NonZeroUsize::new(4096).unwrap(), "naming")
                .unwrap_err()
                .contains("anchor")
        );
    }
}
