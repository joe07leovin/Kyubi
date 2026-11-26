//! Drift: what a site runs (its sealed log) against what its environment's tree says. Nothing is
//! applied by drift detection; a definition behind the tree, or one whose file was changed
//! outside review, is an item for a person to decide.
use crate::export::{Entry, path_of};
use crate::file::{Kind, Trust, hash_of, read};
use std::collections::BTreeMap;
use std::path::Path;

/// Where one definition stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The site runs what the tree says.
    InStep,
    /// Sealed on the site, not (yet) in the tree: export it for review.
    Ahead,
    /// In the tree, not running on the site: a version waiting for the site's approval.
    Behind,
    /// The tree's file does not read (edited, foreign key, wrong place): changed outside review.
    ChangedOutsideReview,
}

/// One definition's drift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift {
    /// Its file, from the tree's root.
    pub path: String,
    /// Where it stands.
    pub state: State,
    /// In plain words.
    pub words: String,
}

impl Drift {
    /// Whether a person decides it (Decisions): behind, or changed outside review.
    pub fn needs_a_decision(&self) -> bool {
        matches!(self.state, State::Behind | State::ChangedOutsideReview)
    }
}

/// The drift of `kind` between the site's running definitions and the tree at `root`.
///
/// # Errors
/// The tree's folder for `kind` cannot be read.
pub fn drift(
    kind: Kind,
    running: &[Entry],
    root: &Path,
    trust: &Trust,
    limits: kyubi_strict::Limits,
    max_files: usize,
) -> std::io::Result<Vec<Drift>> {
    let mut tree = BTreeMap::new();
    let dir = root.join(kind.as_str());
    match std::fs::read_dir(&dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".yaml") {
                    continue;
                }
                if tree.len() == max_files {
                    return Err(std::io::Error::other(format!(
                        "{} holds more than {max_files} definitions",
                        dir.display()
                    )));
                }
                let text = std::fs::read_to_string(entry.path())?;
                tree.insert(format!("{}/{name}", kind.as_str()), text);
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut out = Vec::new();
    for entry in running.iter().filter(|e| e.kind == kind) {
        let path = path_of(kind, &entry.id);
        let words;
        let state = match tree.remove(&path) {
            None => {
                words = format!(
                    "{} v{} runs here and is not in the tree",
                    entry.id, entry.version
                );
                State::Ahead
            }
            Some(text) => match read(&text, limits, trust) {
                Ok(file) if file.id == entry.id && file.hash == hash_of(&entry.canonical) => {
                    words = format!("{} v{} runs as the tree says", entry.id, entry.version);
                    State::InStep
                }
                Ok(file) if file.id == entry.id => {
                    words = format!(
                        "{} v{} waits in the tree; v{} runs here",
                        entry.id, file.version, entry.version
                    );
                    State::Behind
                }
                Ok(file) => {
                    words = format!("{path} defines {} instead", file.id);
                    State::ChangedOutsideReview
                }
                Err(refused) => {
                    words = format!("{path}: {refused}");
                    State::ChangedOutsideReview
                }
            },
        };
        out.push(Drift { path, state, words });
    }
    for (path, text) in tree {
        let (state, words) = match read(&text, limits, trust) {
            Ok(file) if path == path_of(kind, &file.id) => (
                State::Behind,
                format!(
                    "{} v{} is in the tree and does not run here",
                    file.id, file.version
                ),
            ),
            Ok(file) => (
                State::ChangedOutsideReview,
                format!("{path} defines {} instead", file.id),
            ),
            Err(refused) => (State::ChangedOutsideReview, format!("{path}: {refused}")),
        };
        out.push(Drift { path, state, words });
    }
    Ok(out)
}
