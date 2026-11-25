//! Export: sealed definitions written into a working tree as signed files, one per definition at
//! a stable path (`<kind>/<id>.yaml`), each written atomically. Kyubi writes; people and CI
//! commit and push.
use crate::file::{Kind, Refused, Sealed, SigningKey, write};
use std::path::{Path, PathBuf};

/// One sealed definition to export.
pub struct Entry {
    /// What it defines.
    pub kind: Kind,
    /// Its id (a plain name).
    pub id: String,
    /// Its version.
    pub version: u32,
    /// Its canonical text.
    pub canonical: String,
    /// Where it was sealed.
    pub sealed: Sealed,
}

/// How much one export may write.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Most definitions.
    pub files: usize,
    /// Most bytes in all.
    pub bytes: usize,
}

/// What an export did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Exported {
    /// Files written (new or changed), by path from the tree's root.
    pub written: Vec<String>,
    /// Files already as they would be written.
    pub unchanged: usize,
}

/// Why an export stopped.
#[derive(Debug, thiserror::Error)]
pub enum Stopped {
    /// A definition could not be written as a file.
    #[error("{id}: {refused}")]
    Refused {
        /// Its id.
        id: String,
        /// Why.
        refused: Refused,
    },
    /// Over the budget; nothing past it is written.
    #[error("the export is over its budget ({0})")]
    Budget(&'static str),
    /// The working tree could not be written.
    #[error("{path}: {error}")]
    Io {
        /// Where.
        path: PathBuf,
        /// Why.
        error: std::io::Error,
    },
}

/// The path of a definition's file in a working tree.
pub fn path_of(kind: Kind, id: &str) -> String {
    format!("{}/{id}.yaml", kind.as_str())
}

/// Write `entries` into the working tree at `root`, signed with `key`, within `budget`. Every
/// file is checked before any is written, so a refused entry or an export over budget writes
/// nothing.
///
/// # Errors
/// An entry that cannot be a file, an export over budget, or the tree cannot be written.
pub fn export(
    root: &Path,
    entries: impl IntoIterator<Item = Entry>,
    key: &SigningKey,
    budget: Budget,
) -> Result<Exported, Stopped> {
    let mut files = Vec::new();
    let mut bytes = 0usize;
    for entry in entries {
        if files.len() == budget.files {
            return Err(Stopped::Budget("definitions"));
        }
        let text = write(
            entry.kind,
            &entry.id,
            entry.version,
            &entry.canonical,
            entry.sealed,
            key,
        )
        .map_err(|refused| Stopped::Refused {
            id: entry.id.clone(),
            refused,
        })?;
        bytes = bytes.saturating_add(text.len());
        if bytes > budget.bytes {
            return Err(Stopped::Budget("bytes"));
        }
        files.push((path_of(entry.kind, &entry.id), text));
    }
    let mut done = Exported::default();
    for (relative, text) in files {
        let path = root.join(&relative);
        if std::fs::read(&path).ok().as_deref() == Some(text.as_bytes()) {
            done.unchanged += 1;
            continue;
        }
        let io = |error| Stopped::Io {
            path: path.clone(),
            error,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        kyubi_fs::save(&path, text.as_bytes()).map_err(io)?;
        done.written.push(relative);
    }
    Ok(done)
}
