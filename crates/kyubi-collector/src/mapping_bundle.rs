//! The stored mapping and the pattern rules, kept together as one versioned bundle (ADR 0009).
//!
//! Next to the store (`mapping.csv`) lives a folder `mapping.csv.bundles/`. Each import writes a
//! new numbered folder (`0001`, `0002`, …) holding `mapping.csv` and `pattern-rules.csv`, then
//! switches the one-line file `current` to name it, by an atomic rename. The new folder's files
//! and directory entries are flushed to disk before `current` is switched, so a crash never leaves
//! `current` naming a bundle whose files are not there. Until that rename the previous bundle is
//! the current one, whole; an import that stops half way leaves at worst an unused folder. Earlier
//! bundles are kept. A store with no `current` file is the older layout
//! (`mapping.csv` and `pattern-rules.csv` side by side) and is read as it is.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};

use crate::files::save;

/// The file in the bundles folder that names the current bundle.
const CURRENT: &str = "current";
/// The mapping inside a bundle.
const MAPPING: &str = "mapping.csv";
/// The pattern rules inside a bundle.
const RULES: &str = kyubi_context::mapping_prefill::RULES_FILE;

/// Where the files of one bundle are. The files may not exist: a store with nothing imported yet,
/// or a bundle with no rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The mapping CSV.
    pub mapping: PathBuf,
    /// The pattern rules CSV.
    pub rules: PathBuf,
}

/// The folder that holds the bundles of `store`.
fn bundles_dir(store: &Path) -> PathBuf {
    let mut name = store.file_name().unwrap_or_default().to_os_string();
    name.push(".bundles");
    store.with_file_name(name)
}

/// The folder of bundle `name` of `store`.
pub(crate) fn folder(store: &Path, name: &str) -> PathBuf {
    bundles_dir(store).join(name)
}

/// The mapping file inside bundle `name` of `store`.
pub(crate) fn mapping_path(store: &Path, name: &str) -> PathBuf {
    folder(store, name).join(MAPPING)
}

/// The name in the `current` pointer, or `None` if nothing is current yet.
pub fn current_name(store: &Path) -> anyhow::Result<Option<String>> {
    let pointer = bundles_dir(store).join(CURRENT);
    match std::fs::read_to_string(&pointer) {
        Ok(text) => {
            let name = text.trim();
            Ok((!name.is_empty()).then(|| name.to_owned()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", pointer.display())),
    }
}

/// The interrupted-import marker of `store` (ADR 0009; C04).
pub(crate) fn marker_path(store: &Path) -> PathBuf {
    bundles_dir(store).join("import.pending")
}

/// Writes the import marker durably: its contents and its directory entry are flushed, so a crash
/// right after cannot lose the record of an in-flight import.
pub(crate) fn write_marker(store: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = bundles_dir(store);
    create_dir_durable(&dir)?;
    save(&marker_path(store), bytes)?;
    sync_dir(&dir)
}

/// The import marker's bytes, or `None` if there is none.
pub fn read_marker(store: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    let path = marker_path(store);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Removes the import marker durably; missing is success.
pub(crate) fn remove_marker(store: &Path) -> anyhow::Result<()> {
    let path = marker_path(store);
    match std::fs::remove_file(&path) {
        Ok(()) => sync_dir(&bundles_dir(store)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("cannot remove {}", path.display())),
    }
}

/// The current bundle of `store`; the older side-by-side files if no bundle was stored yet.
pub fn current(store: &Path) -> anyhow::Result<Bundle> {
    let dir = bundles_dir(store);
    let pointer = dir.join(CURRENT);
    let limit = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
    let text = match kyubi_fs::read_bounded(&pointer, limit) {
        Ok(bytes) => String::from_utf8(bytes).context("invalid mapping bundle pointer")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Bundle {
                mapping: store.to_owned(),
                rules: rules_file(store),
            });
        }
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", pointer.display())),
    };
    let name = text.trim();
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return Err(anyhow!(
            "{} names no bundle ({name:?}); restore it or delete it to start again",
            pointer.display()
        ));
    }
    let folder = dir.join(name);
    Ok(Bundle {
        mapping: folder.join(MAPPING),
        rules: folder.join(RULES),
    })
}

/// Stores `mapping` and the rules as a new bundle and makes it the current one. `rules` of `None`
/// keeps the rules of the current bundle. Returns the new bundle. Production imports go through
/// [`crate::mapping_commit::commit`], which interleaves the recovery marker; this plain
/// stage-then-switch is kept for the bundle tests.
#[cfg(test)]
pub(crate) fn store(store: &Path, mapping: &[u8], rules: Option<&[u8]>) -> anyhow::Result<Bundle> {
    let name = stage(store, mapping, rules)?;
    switch(store, &name)?;
    current(store)
}

/// The number of the highest bundle folder, 0 if none.
fn highest(dir: &Path) -> anyhow::Result<u32> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", dir.display())),
    };
    let mut top = 0;
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
        if let Some(n) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        {
            top = top.max(n);
        }
    }
    Ok(top)
}

/// Writes the new bundle's folder and makes its contents and directory entries durable; nothing
/// points at it yet. Returns its name. A sync failure here stops the import before `current` is
/// published, so a crash cannot leave `current` naming a bundle whose files are not on disk.
pub(crate) fn stage(store: &Path, mapping: &[u8], rules: Option<&[u8]>) -> anyhow::Result<String> {
    stage_revision(store, mapping, rules, None)
}

/// Stage a complete revision. Mapping-only imports preserve collection bytes.
pub(crate) fn stage_revision(
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    collection: Option<&[u8]>,
) -> anyhow::Result<String> {
    let kept_collection = match collection {
        Some(_) => None,
        None => read_collection(store)?,
    };
    let dir = bundles_dir(store);
    create_dir_durable(&dir)?;
    let kept_rules = match rules {
        Some(_) => None,
        None => read_optional(&current(store)?.rules)?,
    };
    let name = format!("{:04}", highest(&dir)? + 1);
    let folder = dir.join(&name);
    std::fs::create_dir(&folder).with_context(|| format!("cannot create {}", folder.display()))?;
    save(&folder.join(MAPPING), mapping)?;
    if let Some(rules) = rules.or(kept_rules.as_deref()) {
        save(&folder.join(RULES), rules)?;
    }
    if let Some(bytes) = collection.or(kept_collection.as_deref()) {
        save(&folder.join("collection.json"), bytes)?;
    }
    // The files first, then the folder's own entry in the bundles directory: both durable before
    // anything names this bundle.
    sync_dir(&folder)?;
    sync_dir(&dir)?;
    Ok(name)
}

/// Makes the bundle `name` the current one, atomically, and flushes the directory so the switch
/// survives a crash.
pub(crate) fn switch(store: &Path, name: &str) -> anyhow::Result<()> {
    let dir = bundles_dir(store);
    save(&dir.join(CURRENT), name.as_bytes())?;
    sync_dir(&dir)
}

/// Flushes a directory's own entry list to disk, so files and folders created or renamed in it
/// survive a crash (a parent-directory fsync; done by opening the directory read-only and syncing
/// it). Any failure is surfaced, never swallowed.
fn sync_dir(dir: &Path) -> anyhow::Result<()> {
    kyubi_fs::sync_dir(dir).with_context(|| format!("cannot flush the directory {}", dir.display()))
}

/// Creates `dir` and any missing ancestors, flushing each parent so the new entries are durable.
/// An ancestor that already exists is left alone; a level another process created in the meantime
/// is accepted.
pub(crate) fn create_dir_durable(dir: &Path) -> anyhow::Result<()> {
    kyubi_fs::create_dir_durable(dir)
        .with_context(|| format!("cannot create durable directory {}", dir.display()))
}
/// Current collection overlay, absent for pre-workspace bundles.
pub fn read_collection(store: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    match current_name(store)? {
        None => Ok(None),
        Some(name) => read_collection_at(store, &name),
    }
}

/// Collection bytes for a pinned bundle; read errors must not become defaults.
pub(crate) fn read_collection_at(store: &Path, name: &str) -> anyhow::Result<Option<Vec<u8>>> {
    match std::fs::read(folder(store, name).join("collection.json")) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Workspace digest binds mapping, rules and collection using length framing.
/// Legacy mapping-only provenance retains its historical mapping SHA-256.
pub(crate) fn revision_digest(store: &Path, name: &str) -> anyhow::Result<Option<String>> {
    let Some(collection) = read_collection_at(store, name)? else {
        return Ok(None);
    };
    let mapping = std::fs::read(mapping_path(store, name))?;
    let rules = match std::fs::read(folder(store, name).join(RULES)) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    Ok(Some(kyubi_config::workspace_snapshot::revision_digest(
        &mapping,
        rules.as_deref(),
        &collection,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_bundle_keeps_the_rules_unless_given_new_ones_and_the_old_bundle_stays() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("mapping.csv");
        let first = store(&store_path, b"m1", Some(b"r1")).unwrap();
        let second = store(&store_path, b"m2", None).unwrap();
        assert_eq!(std::fs::read(&second.mapping).unwrap(), b"m2");
        assert_eq!(
            std::fs::read(&second.rules).unwrap(),
            b"r1",
            "rules carried"
        );
        assert_ne!(first, second);
        assert_eq!(
            std::fs::read(&first.mapping).unwrap(),
            b"m1",
            "previous kept"
        );
        let third = store(&store_path, b"m3", Some(b"r3")).unwrap();
        assert_eq!(std::fs::read(&third.rules).unwrap(), b"r3");
        assert_eq!(current(&store_path).unwrap(), third);
    }

    #[test]
    fn an_interrupted_import_leaves_the_previous_bundle_intact() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("mapping.csv");
        let before = store(&store_path, b"m1", Some(b"r1")).unwrap();
        // Stopped after the new folder was written, before `current` was switched.
        stage(&store_path, b"m2", Some(b"r2")).unwrap();
        assert_eq!(current(&store_path).unwrap(), before);
        assert_eq!(std::fs::read(&before.mapping).unwrap(), b"m1");
        assert_eq!(std::fs::read(&before.rules).unwrap(), b"r1");
        // A folder with only half of its files is as harmless.
        let half = bundles_dir(&store_path).join("0003");
        std::fs::create_dir(&half).unwrap();
        std::fs::write(half.join(MAPPING), b"partial").unwrap();
        assert_eq!(current(&store_path).unwrap(), before);
        // The next import goes on from the highest folder and switches only when whole.
        let next = store(&store_path, b"m4", None).unwrap();
        assert!(next.mapping.ends_with("0004/mapping.csv"), "{next:?}");
        assert_eq!(std::fs::read(&next.rules).unwrap(), b"r1");
    }

    #[test]
    fn a_bundle_is_fully_on_disk_before_anything_names_it_even_in_an_absent_tree() {
        let dir = tempfile::tempdir().unwrap();
        // The whole tree down to the store is absent: staging must create and flush it.
        let store_path = dir.path().join("a").join("b").join("mapping.csv");
        let name = stage(&store_path, b"m1", Some(b"r1")).unwrap();
        let folder = bundles_dir(&store_path).join(&name);
        // Contents and their folder are persisted, but no `current` names the bundle yet.
        assert_eq!(std::fs::read(folder.join(MAPPING)).unwrap(), b"m1");
        assert_eq!(std::fs::read(folder.join(RULES)).unwrap(), b"r1");
        assert!(!bundles_dir(&store_path).join(CURRENT).exists());
        assert_eq!(current(&store_path).unwrap().mapping, store_path);
        // Only after switch does the bundle become current, with its files intact.
        switch(&store_path, &name).unwrap();
        let now = current(&store_path).unwrap();
        assert_eq!(now.mapping, folder.join(MAPPING));
        assert_eq!(std::fs::read(&now.mapping).unwrap(), b"m1");
    }

    #[test]
    fn a_directory_sync_surfaces_an_error_instead_of_swallowing_it() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("not-a-directory");
        assert!(sync_dir(&missing).is_err());
        // A real directory syncs cleanly.
        sync_dir(dir.path()).unwrap();
    }

    #[test]
    fn without_bundles_the_older_side_by_side_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("mapping.csv");
        let found = current(&store_path).unwrap();
        assert_eq!(found.mapping, store_path);
        assert_eq!(found.rules, dir.path().join("site-rules.csv"));
    }
}

/// An optional stored file: only "not found" means absent. Any other read failure (permissions,
/// a directory in its place, an I/O error) is an error, never silently "no rules", so a new
/// revision can never be staged without the rules it should carry over (peer review F01).
pub fn read_optional(path: &std::path::Path) -> anyhow::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

#[cfg(test)]
mod optional_file_tests {
    use super::read_optional;

    /// Peer review F01: only a missing file is "no rules"; a directory in its place (any read
    /// failure) is an error, so a revision is never staged without the rules it carries.
    #[test]
    fn only_not_found_means_absent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("rules.csv");
        assert_eq!(read_optional(&missing).unwrap(), None);
        std::fs::write(&missing, b"rule").unwrap();
        assert_eq!(
            read_optional(&missing).unwrap().as_deref(),
            Some(&b"rule"[..])
        );
        let not_a_file = dir.path().join("rules-dir");
        std::fs::create_dir(&not_a_file).unwrap();
        assert!(read_optional(&not_a_file).is_err());
    }
}

/// The stored pattern rules next to `beside` (the configuration or the mapping store): the
/// workbook's pattern rules sheet as kept by `mapping import`. Missing file, no rules.
pub(crate) fn rules_file(beside: &std::path::Path) -> std::path::PathBuf {
    beside.with_file_name(kyubi_context::mapping_prefill::RULES_FILE)
}
