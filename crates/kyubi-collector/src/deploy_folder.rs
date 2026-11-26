//! Where the data folders the program reads at run time live: beside the program (as every
//! release form installs them, packaging/data-folders.toml), else the repository's. Shared by
//! the deploy role (deploy/ packs), the screens (starters, the Form's schema packs and site
//! templates) and the context settings (the shipped schema folder when none is configured).
use anyhow::ensure;
use std::path::{Path, PathBuf};

/// The data folder `name` (`deploy`, `context`) beside the program, else the repository's;
/// only one that holds `inner` (`packs`, `schema`).
pub fn data_folder(name: &str, inner: &str) -> Option<PathBuf> {
    // The real program, not a link to it (the macOS command link, /usr/bin/kyubi).
    let beside = std::env::current_exe()
        .ok()
        .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe))
        .and_then(|exe| exe.parent().map(|p| p.join(name)));
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name);
    [beside, Some(repository)]
        .into_iter()
        .flatten()
        .find(|f| f.join(inner).is_dir())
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
