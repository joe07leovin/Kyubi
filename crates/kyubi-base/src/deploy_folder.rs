//! Where the deploy packs and starters live: deploy/ beside the program, else the repository's.
//! Shared by the deploy role (which renders them) and the screens (which offer the starters).
use anyhow::ensure;
use std::path::{Path, PathBuf};

/// The folder of packs: the one given, else deploy/ beside the program, else the repository's.
pub fn packs_folder(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(folder) = given {
        return Ok(folder);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("deploy")));
    if let Some(folder) = beside.filter(|f| f.join("packs").is_dir()) {
        return Ok(folder);
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
    ensure!(
        repository.join("packs").is_dir(),
        "no deploy packs found: put deploy/ beside the program or give --packs"
    );
    Ok(repository)
}
