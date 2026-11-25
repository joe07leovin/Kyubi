//! A serialized writer for a site log with an injected append operation.
use anyhow::Result;
use kyubi_core::{LogKind, Record};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A log beside the state store that one change at a time is sealed into: the handle owns the
/// lock, so a check and its records see one log. Built once per log and passed to its writers.
pub struct Writing {
    config: PathBuf,
    append: Box<dyn Fn(Vec<Record>) -> Result<()> + Send + Sync>,
    kind: LogKind,
    lock: Mutex<()>,
}

impl Writing {
    /// Construct a handle over the supplied durable append operation.
    pub fn new(
        config: &Path,
        kind: LogKind,
        append: impl Fn(Vec<Record>) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            config: config.to_owned(),
            kind,
            append: Box::new(append),
            lock: Mutex::new(()),
        }
    }

    /// The configuration the log belongs to.
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// Run `change` (its check and the records it makes) while no other change of this log
    /// runs, and seal the records it returns; `unavailable` says a log that cannot be written.
    ///
    /// # Errors
    /// What `change` refuses, or `unavailable` when the log cannot be written.
    pub fn seal_if<T, E>(
        &self,
        change: impl FnOnce() -> std::result::Result<(Vec<Record>, T), E>,
        unavailable: impl FnOnce(anyhow::Error) -> E,
    ) -> std::result::Result<T, E> {
        let Ok(_held) = self.lock.lock() else {
            return Err(unavailable(anyhow::anyhow!(
                "the {} log's writer failed",
                self.kind.as_str()
            )));
        };
        let (records, value) = change()?;
        (self.append)(records).map_err(unavailable)?;
        Ok(value)
    }

    /// Seal `records` with no check (a log's first records, a test's).
    ///
    /// # Errors
    /// The log cannot be written.
    pub fn seal(&self, records: Vec<Record>) -> Result<()> {
        self.seal_if(|| Ok((records, ())), |e| e)
    }
}
