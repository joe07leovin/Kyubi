//! Where the data folders the program reads at run time live: beside the program (as every
//! release form installs them, packaging/data-folders.toml). A development build, and only a
//! development build, falls back to the repository's: an installed program never reads the
//! tree it was built from, or an incomplete install would go unnoticed until that tree moved.
//! Shared by
//! the deploy role (deploy/ packs), the screens (starters, the Form's schema packs and site
//! templates) and the context settings (the shipped schema folder when none is configured).
use anyhow::ensure;
use std::path::{Path, PathBuf};

/// The folder the program itself is in: the real program, not a link to it (the macOS command
/// link, /usr/bin/kyubi).
fn beside_program() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe))
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// The data folder `name` (`deploy`, `context`) beside the program, else (a development build
/// only) the repository's; only one that holds `inner` (`packs`, `schema`).
pub fn data_folder(name: &str, inner: &str) -> Option<PathBuf> {
    let beside = beside_program().map(|dir| dir.join(name));
    let repository = cfg!(debug_assertions).then(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(name)
    });
    [beside, repository]
        .into_iter()
        .flatten()
        .find(|f| f.join(inner).is_dir())
}

/// The data folders every release form ships (packaging/data-folders.toml, the one list) that
/// are not in `dir`.
fn missing_in(dir: &Path) -> Vec<PathBuf> {
    let shipped: toml::Table =
        toml::from_str(include_str!("../../../packaging/data-folders.toml")).unwrap_or_default();
    shipped
        .get("folders")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|folder| folder.get("path").and_then(toml::Value::as_str))
        .map(|path| dir.join(path))
        .filter(|folder| !folder.is_dir())
        .collect()
}

/// Refuses an install that lacks its data folders, naming them. A development build reads the
/// repository and is never refused.
///
/// # Errors
/// A shipped data folder is not beside the program.
pub fn installed_whole() -> anyhow::Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let Some(dir) = beside_program() else {
        return Ok(());
    };
    let missing = missing_in(&dir);
    ensure!(
        missing.is_empty(),
        "this install is incomplete: {} not found beside the program in {}. Install the release package, which carries them; the program file alone is not an install",
        missing
            .iter()
            .filter_map(|folder| folder.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(", "),
        dir.display()
    );
    Ok(())
}

/// The shipped schema packs (context/schema), for a site whose settings name no folder.
pub fn schema_folder() -> Option<PathBuf> {
    data_folder("context", "schema").map(|f| f.join("schema"))
}

/// One of the shipped context folders (`naming`, `dictionary`), for a site whose settings
/// name no folder.
pub fn context_folder(inner: &str) -> Option<PathBuf> {
    data_folder("context", inner).map(|f| f.join(inner))
}

/// The folder of packs: the one given, else deploy/ beside the program, else the repository's.
pub fn packs_folder(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(folder) = given {
        return Ok(folder);
    }
    let found = data_folder("deploy", "packs");
    ensure!(
        found.is_some(),
        "no deploy packs found: put deploy/ beside the program or give --packs"
    );
    Ok(found.unwrap_or_default())
}

#[cfg(test)]
mod whole_tests {
    use super::*;

    #[test]
    fn an_install_without_its_data_folders_names_each_and_a_whole_one_names_none() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let missing = missing_in(dir.path());
        // The one list: every folder the release forms ship, read from packaging/data-folders.toml.
        assert!(missing.len() >= 5, "{missing:?}");
        assert!(missing.iter().any(|f| f.ends_with("context")));
        for folder in &missing {
            std::fs::create_dir(folder).unwrap_or_else(|e| panic!("{e}"));
        }
        assert!(missing_in(dir.path()).is_empty());
        // The repository itself is whole, or the list names a folder that does not exist.
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(missing_in(&repository).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_schema_packs_are_found() {
        let folder = schema_folder().expect("context/schema");
        assert!(folder.ends_with("schema") && folder.is_dir());
        assert!(data_folder("deploy", "packs").is_some());
        assert!(context_folder("naming").is_some_and(|f| f.ends_with("naming")));
        assert!(context_folder("dictionary").is_some());
        assert!(data_folder("context", "no-such-folder").is_none());
    }
}
