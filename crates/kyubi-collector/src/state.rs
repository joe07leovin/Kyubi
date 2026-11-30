//! The edge's state folder: runtime files (mapping bundles, mapping history, ontology proposals,
//! lock files) live here, next to the log, and never in `config/`, which keeps hand-edited
//! settings only.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::channels::Channels;

/// The stored mapping's name; its bundles, lock and history are named after it.
pub const STORE: &str = "mapping.csv";

/// What used to live next to `channels.toml` and now lives in the state folder.
pub const MOVED: [&str; 5] = [
    "mapping.csv",
    kyubi_context::mapping_prefill::RULES_FILE,
    "mapping.csv.bundles",
    "mapping-history",
    "ontology-proposals.jsonl",
];

/// The folder `--state` named, if it did: it replaces the configured state folder for every command.
static OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Uses `dir` as the state folder (`--state`), set once at startup before any command reads it.
pub fn set_override(dir: PathBuf) {
    let _ = OVERRIDE.set(dir);
}

/// Where the schema packs a person uploaded for this site are kept (the company's own), in the
/// state folder so the service may write them.
pub fn schema_packs_dir(config: &Path) -> PathBuf {
    dir(config).join("schema-packs")
}

/// The same for configuration already read (no second read of it).
pub(crate) fn schema_packs_of(channels: &Channels) -> PathBuf {
    dir_of(channels).join("schema-packs")
}

/// The state folder of configuration already read, respecting the process state override.
pub(crate) fn dir_of(channels: &Channels) -> PathBuf {
    OVERRIDE
        .get()
        .cloned()
        .unwrap_or_else(|| channels.state_dir())
}

/// The state folder: `[edge] state_dir`, else the folder that holds the log (`data/`). A
/// configuration that cannot be read gives the default, as `read` says so itself.
pub fn dir(config: &Path) -> PathBuf {
    if let Some(dir) = OVERRIDE.get() {
        return dir.clone();
    }
    // The file alone: no packs, no site words (only where the state folder is).
    Channels::load_file(config).map_or_else(
        |_| Channels::default_state_dir(),
        |channels| channels.state_dir(),
    )
}

/// The folder an earlier version kept its state files in: beside `config`.
fn legacy_dir(config: &Path) -> PathBuf {
    let from = config.with_file_name("");
    if from.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        from
    }
}

/// Whether any of the moved files is in `dir`.
fn holds_state(dir: &Path) -> bool {
    MOVED
        .iter()
        .any(|name| std::fs::symlink_metadata(dir.join(name)).is_ok())
}

/// Whether the state files are still beside `config` (the older layout): some are there and the
/// state folder has none. Looks only; never writes.
fn is_legacy(config: &Path, state: &Path) -> bool {
    // A named folder is a clean start: never fall back to files beside the configuration.
    if OVERRIDE.get().is_some() {
        return false;
    }
    let from = legacy_dir(config);
    from != state && holds_state(&from) && !holds_state(state)
}

/// The stored mapping file (the base name of its bundles, history, proposals and lock), always in
/// the state folder. A pure lookup: it writes nothing, so every read-only command can call it.
pub fn store(config: &Path) -> PathBuf {
    dir(config).join(STORE)
}

/// Mapping store for an already captured configuration, respecting the process state override.
pub fn store_for_channels(channels: &Channels) -> PathBuf {
    dir_of(channels).join(STORE)
}

/// Refuses to go on while files an earlier version kept beside `config` are still there and the
/// state folder has none: they are never used in place. `kyubi state migrate` moves them.
pub fn refuse_old_layout(config: &Path) -> anyhow::Result<()> {
    let state = dir(config);
    if is_legacy(config, &state) {
        anyhow::bail!(
            "state files from an earlier version are beside {}, where they are no longer read; run `kyubi state migrate` to move them into {}",
            config.display(),
            state.display()
        );
    }
    Ok(())
}

/// `kyubi state migrate`: moves the files an earlier version kept beside `config` into the
/// state folder, under the same lock an import takes, and prints each move on standard output.
pub fn migrate_command(config: &Path) -> anyhow::Result<()> {
    use anyhow::Context as _;

    let state = dir(config);
    if !is_legacy(config, &state) {
        println!(
            "Nothing to move: the state files are not beside {}.",
            config.display()
        );
        return Ok(());
    }
    // The legacy store's lock is the one a running import holds; the lock file stays where it is.
    let lock = crate::files::lock_destination(&legacy_dir(config).join(STORE))?;
    std::fs::create_dir_all(&state)
        .with_context(|| format!("cannot create the state folder {}", state.display()))?;
    migrate(config, &state, &mut std::io::stdout());
    drop(lock);
    Ok(())
}

/// Moves (not copies) the old files from beside `config` into `state`; an existing destination
/// is left alone and said so.
fn migrate(config: &Path, state: &Path, report: &mut dyn std::io::Write) {
    let from = legacy_dir(config);
    if from == state {
        return;
    }
    for name in MOVED {
        let old = from.join(name);
        if std::fs::symlink_metadata(&old).is_err() {
            continue;
        }
        let new = state.join(name);
        if std::fs::symlink_metadata(&new).is_ok() {
            let _ = writeln!(
                report,
                "warning: {} was not moved: {} already exists",
                old.display(),
                new.display()
            );
            continue;
        }
        let moved = std::fs::create_dir_all(state).and_then(|()| std::fs::rename(&old, &new));
        let _ = match moved {
            Ok(()) => writeln!(report, "moved {} -> {}", old.display(), new.display()),
            Err(e) => writeln!(report, "warning: cannot move {}: {e}", old.display()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_are_moved_once_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let state = dir.path().join("state");
        std::fs::create_dir_all(config.join("mapping.csv.bundles")).unwrap();
        std::fs::write(config.join("channels.toml"), "x").unwrap();
        std::fs::write(config.join("ontology-proposals.jsonl"), "p").unwrap();
        let mut said = Vec::new();
        migrate(&config.join("channels.toml"), &state, &mut said);
        let said = String::from_utf8(said).unwrap();
        assert!(
            said.contains("ontology-proposals.jsonl") && said.contains("bundles"),
            "{said}"
        );
        assert!(state.join("mapping.csv.bundles").is_dir());
        assert!(state.join("ontology-proposals.jsonl").is_file());
        assert!(!config.join("ontology-proposals.jsonl").exists());
        assert!(config.join("channels.toml").is_file(), "settings stay");
        let mut again = Vec::new();
        migrate(&config.join("channels.toml"), &state, &mut again);
        assert!(again.is_empty());
    }

    #[test]
    fn old_layout_is_refused_until_migrated_and_never_read_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config").join("channels.toml");
        let state = dir.path().join("state");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            &config,
            format!("[edge]\nid='state-fixture'\nstate_dir={state:?}\n"),
        )
        .unwrap();
        std::fs::write(config.with_file_name("mapping.csv"), "old").unwrap();
        assert_eq!(store(&config), state.join(STORE));
        let refused = refuse_old_layout(&config).unwrap_err().to_string();
        assert!(refused.contains("kyubi state migrate"), "{refused}");
        migrate(&config, &state, &mut Vec::new());
        refuse_old_layout(&config).unwrap();
        assert_eq!(std::fs::read(store(&config)).unwrap(), b"old");
    }

    #[test]
    fn an_existing_destination_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("mapping.csv"), "new").unwrap();
        std::fs::write(dir.path().join("mapping.csv"), "old").unwrap();
        let mut said = Vec::new();
        migrate(&dir.path().join("channels.toml"), &state, &mut said);
        assert!(String::from_utf8(said).unwrap().contains("already exists"));
        assert_eq!(std::fs::read(state.join("mapping.csv")).unwrap(), b"new");
        assert_eq!(
            std::fs::read(dir.path().join("mapping.csv")).unwrap(),
            b"old"
        );
    }
}
