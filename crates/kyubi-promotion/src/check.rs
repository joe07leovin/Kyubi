//! The promotion check: what changes between two environments' working trees, each file
//! checked (strict, hash, signature) and each change said in plain words by its kind's
//! explainer, which also parses the definition (a definition that does not parse is refused).
//! A commit or pull request to the next environment carries this; CI runs the same check.
use crate::file::{Definition, Kind, Trust, read};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a kind says about a definition and its change: plain words, or why it does not parse.
pub trait Explain {
    /// The change from `before` (none when new) to `after` in plain words.
    ///
    /// # Errors
    /// `after` is not a valid definition of `kind`.
    fn explain(&self, kind: Kind, before: Option<&str>, after: &str)
    -> Result<Vec<String>, String>;
}

/// One definition that differs between the environments.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    /// Its file, from the tree's root.
    pub path: String,
    /// Its version in the environment promoted from, and in the one promoted to.
    pub versions: (Option<u32>, Option<u32>),
    /// What changes, in plain words (or why it cannot be promoted).
    pub words: Vec<String>,
    /// Whether it may be promoted.
    pub passes: bool,
}

/// What the check found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The definitions that differ.
    pub changes: Vec<Change>,
    /// Files that were refused, with why.
    pub refused: Vec<(String, String)>,
}

impl Report {
    /// Whether everything may be promoted.
    pub fn passes(&self) -> bool {
        self.refused.is_empty() && self.changes.iter().all(|c| c.passes)
    }
}

/// How much one check may read.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Most files in one tree.
    pub files: usize,
}

/// Why the check could not run.
#[derive(Debug, thiserror::Error)]
pub enum Stopped {
    /// A tree is missing or unreadable.
    #[error("{0}: {1}")]
    Tree(PathBuf, std::io::Error),
    /// A tree has more definition files than the budget.
    #[error("{0} holds more than {1} definition files")]
    Budget(PathBuf, usize),
}

fn files(root: &Path, budget: Budget) -> Result<BTreeMap<String, String>, Stopped> {
    let mut out = BTreeMap::new();
    for kind in ["rule", "pack", "formula", "grammar"] {
        let dir = root.join(kind);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(Stopped::Tree(dir, e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| Stopped::Tree(dir.clone(), e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".yaml") {
                continue;
            }
            if out.len() == budget.files {
                return Err(Stopped::Budget(root.to_owned(), budget.files));
            }
            let text = std::fs::read_to_string(entry.path())
                .map_err(|e| Stopped::Tree(entry.path(), e))?;
            out.insert(format!("{kind}/{name}"), text);
        }
    }
    Ok(out)
}

/// Compare the tree promoted `from` with the tree promoted `to`.
///
/// # Errors
/// A tree is missing, unreadable or over budget.
pub fn check(
    from: &Path,
    to: &Path,
    trust: &Trust,
    limits: kyubi_strict::Limits,
    explain: &dyn Explain,
    budget: Budget,
) -> Result<Report, Stopped> {
    if !from.is_dir() {
        return Err(Stopped::Tree(
            from.to_owned(),
            std::io::Error::new(std::io::ErrorKind::NotFound, "no such working tree"),
        ));
    }
    let (source, target) = (files(from, budget)?, files(to, budget)?);
    let mut report = Report::default();
    let read_one = |path: &str, text: &str, report: &mut Report| -> Option<Definition> {
        match read(text, limits, trust) {
            Ok(d) if crate::export::path_of(d.kind, &d.id) == path => Some(d),
            Ok(d) => {
                report.refused.push((
                    path.to_owned(),
                    format!("it defines {} {}, not this path", d.kind.as_str(), d.id),
                ));
                None
            }
            Err(e) => {
                report.refused.push((path.to_owned(), e.to_string()));
                None
            }
        }
    };
    for (path, text) in &source {
        let Some(after) = read_one(path, text, &mut report) else {
            continue;
        };
        let before = target.get(path).and_then(|t| read(t, limits, trust).ok());
        if before.as_ref().is_some_and(|b| b.hash == after.hash) {
            continue;
        }
        let (words, passes) = match explain.explain(
            after.kind,
            before.as_ref().map(|b| b.canonical.as_str()),
            &after.canonical,
        ) {
            Ok(words) => (words, true),
            Err(why) => (vec![format!("does not parse: {why}")], false),
        };
        report.changes.push(Change {
            path: path.clone(),
            versions: (Some(after.version), before.map(|b| b.version)),
            words,
            passes,
        });
    }
    for path in target.keys().filter(|p| !source.contains_key(*p)) {
        report.changes.push(Change {
            path: path.clone(),
            versions: (None, None),
            words: vec!["removed in the environment promoted from".into()],
            passes: true,
        });
    }
    Ok(report)
}
