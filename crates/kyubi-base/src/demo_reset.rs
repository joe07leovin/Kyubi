//! `kyubi demo reset --state <dir>`: clears a dedicated demo state folder so the next export
//! starts from fresh guesses (review D05). It deletes only the files the state folder is known to
//! hold, and refuses a folder that holds anything else or that is the configured state folder.

use std::io::Write;
use std::path::Path;

use anyhow::{Context as _, anyhow};

use kyubi_collector::channels::Channels;
use kyubi_collector::state::{MOVED, STORE};

/// What an export or import leaves in a state folder besides [`MOVED`]: the lock sidecar.
fn known(name: &str) -> bool {
    MOVED.contains(&name) || name == format!("{STORE}.lock")
}

/// Runs the command. `--state` is required: the reset never guesses which folder is the demo's.
pub fn run(config: &Path, state: Option<&Path>) -> anyhow::Result<()> {
    let Some(dir) = state else {
        return Err(anyhow!(
            "give --state <dir>: the demo's own state folder, for example --state demo-state"
        ));
    };
    let configured = Channels::load(config).map(|c| c.state_dir()).ok();
    reset(dir, configured.as_deref(), &mut std::io::stdout())
}

/// Removes the state files from `dir`. Nothing is removed unless every entry in `dir` is a known
/// state file, and `dir` is not `configured` (the real state folder).
fn reset(dir: &Path, configured: Option<&Path>, report: &mut dyn Write) -> anyhow::Result<()> {
    if let (Ok(a), Some(Ok(b))) = (dir.canonicalize(), configured.map(Path::canonicalize))
        && a == b
    {
        return Err(anyhow!(
            "{} is the configured state folder, not a demo one; nothing was removed",
            dir.display()
        ));
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            writeln!(
                report,
                "{} does not exist; nothing to reset.",
                dir.display()
            )?;
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", dir.display())),
    };
    let names: Vec<String> = entries
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()
        .with_context(|| format!("cannot read {}", dir.display()))?;
    let strangers: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| !known(n))
        .collect();
    if !strangers.is_empty() {
        return Err(anyhow!(
            "{} holds files that are not demo state ({}); nothing was removed",
            dir.display(),
            strangers.join(", ")
        ));
    }
    for name in &names {
        let path = dir.join(name);
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.with_context(|| format!("cannot remove {}", path.display()))?;
        writeln!(report, "removed {}", path.display())?;
    }
    writeln!(
        report,
        "{} is clean: the next export gives fresh guesses.",
        dir.display()
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_state_files_are_removed_and_a_stranger_stops_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("demo");
        std::fs::create_dir_all(state.join("mapping.csv.bundles")).unwrap();
        std::fs::write(state.join("mapping.csv"), "x").unwrap();
        std::fs::write(state.join("mapping.csv.lock"), "").unwrap();
        std::fs::write(dir.path().join("keep.txt"), "k").unwrap();
        let mut said = Vec::new();
        reset(&state, None, &mut said).unwrap();
        assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0);
        assert!(dir.path().join("keep.txt").is_file());

        std::fs::write(state.join("mapping.csv"), "x").unwrap();
        std::fs::create_dir(state.join("raw")).unwrap();
        let error = reset(&state, None, &mut said).unwrap_err().to_string();
        assert!(error.contains("raw"), "{error}");
        assert!(state.join("mapping.csv").is_file(), "nothing was removed");
    }

    #[test]
    fn the_configured_state_folder_is_never_reset() {
        let dir = tempfile::tempdir().unwrap();
        let error = reset(dir.path(), Some(dir.path()), &mut Vec::new())
            .unwrap_err()
            .to_string();
        assert!(error.contains("configured state folder"), "{error}");
    }

    #[test]
    fn a_missing_folder_is_nothing_to_reset() {
        let dir = tempfile::tempdir().unwrap();
        let mut said = Vec::new();
        reset(&dir.path().join("none"), None, &mut said).unwrap();
        assert!(
            String::from_utf8(said)
                .unwrap()
                .contains("nothing to reset")
        );
    }
}
