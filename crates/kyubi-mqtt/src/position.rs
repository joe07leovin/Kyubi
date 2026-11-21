//! The position file: Kokonoe's [`KokonoePosition`] on disk (ADR 0018, Delivery).
//!
//! Replaced atomically (temporary name, fsync, rename, directory fsync), so
//! it is always the old or the new position. It sits outside the WAL and
//! never changes the WAL format.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kyubi_adapter_contract::{KokonoePosition, PositionError};
use kyubi_core::{LogId, SeqId};

/// What [`PositionFile::load`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PositionLoad {
    /// A valid position for this log.
    Restored(Option<SeqId>),
    /// No file: resume from the first record.
    Missing,
    /// A file that cannot be trusted (unreadable, corrupt, other log):
    /// resume from the first record.
    Untrusted(String),
}

impl PositionLoad {
    /// The position to resume after. Anything but a valid file resumes
    /// from the first record: republish, never skip.
    pub fn position(&self) -> Option<SeqId> {
        match self {
            Self::Restored(p) => *p,
            Self::Missing | Self::Untrusted(_) => None,
        }
    }
}

/// Kokonoe's position file.
#[derive(Debug, Clone)]
pub struct PositionFile {
    path: PathBuf,
}

impl PositionFile {
    /// The position file at `path` (configured, ADR 0018 Config).
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the position for `log`. Never fails: a missing or untrusted
    /// file falls back to the first record and logs a warning saying so.
    pub fn load(&self, log: &LogId) -> PositionLoad {
        let outcome = match fs::read(&self.path) {
            Ok(bytes) => match KokonoePosition::from_bytes(&bytes, log) {
                Ok(p) => PositionLoad::Restored(p.acked()),
                Err(e @ PositionError::WrongLog) => PositionLoad::Untrusted(e.to_string()),
                Err(e) => PositionLoad::Untrusted(format!("corrupt: {e}")),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => PositionLoad::Missing,
            Err(e) => PositionLoad::Untrusted(format!("unreadable: {e}")),
        };
        match &outcome {
            PositionLoad::Restored(p) => {
                tracing::info!(path = %self.path.display(), position = ?p.map(SeqId::get), "kokonoe position restored");
            }
            PositionLoad::Missing => {
                tracing::warn!(path = %self.path.display(), "kokonoe position file missing; republishing from the first record");
            }
            PositionLoad::Untrusted(reason) => {
                tracing::warn!(path = %self.path.display(), %reason, "kokonoe position file not trusted; republishing from the first record");
            }
        }
        outcome
    }

    /// Replaces the file with `position`, atomically.
    pub fn save(&self, position: &KokonoePosition) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        {
            let mut file = File::create(&tmp)?;
            file.write_all(&position.to_bytes())?;
            file.sync_all()?;
        }
        kyubi_fs::rename(&tmp, &self.path)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            kyubi_fs::sync_dir(dir)?;
        }
        Ok(())
    }
}
