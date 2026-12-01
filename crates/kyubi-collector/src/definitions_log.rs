//! The site's definitions log: the sealed versions of what people define (rules, custom
//! schemas), beside the state store. Readers replay it; every change is appended here, one
//! writer at a time in this process.

use anyhow::{Context as _, Result};
use kyubi_core::{Envelope, Limit, LogId, LogKind, LogStore as _, Record};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What appends one change's records to a log and returns once they are durable.
pub(crate) type Append =
    Arc<dyn Fn(&Path, PathBuf, LogKind, Vec<Record>) -> Result<()> + Send + Sync>;

/// A log beside the state store that one change at a time is sealed into: the handle owns the
/// lock, so a check and its records see one log. Built once per log and passed to its writers.
pub struct Writing {
    config: PathBuf,
    folder: PathBuf,
    kind: LogKind,
    lock: Mutex<()>,
    append: Append,
}

impl Writing {
    pub fn definitions(config: &Path) -> Self {
        Self::at(config, dir(config), LogKind::Definitions)
    }

    pub(crate) fn at(config: &Path, folder: PathBuf, kind: LogKind) -> Self {
        Self {
            config: config.to_owned(),
            folder,
            kind,
            lock: Mutex::new(()),
            append: Arc::new(seal_at),
        }
    }

    /// The same log, its records appended by `append` (a test's writer that fails or counts).
    #[cfg(test)]
    pub(crate) fn appending(mut self, append: Append) -> Self {
        self.append = append;
        self
    }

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
        // A change that seals nothing opens no writer.
        if !records.is_empty() {
            (self.append)(&self.config, self.folder.clone(), self.kind, records)
                .map_err(unavailable)?;
        }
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

pub fn dir(config: &Path) -> PathBuf {
    crate::state::store(config).with_file_name("definitions")
}

/// The log's configuration.
///
/// # Errors
/// The edge id cannot be read.
pub fn wal(config: &Path) -> Result<WalConfig> {
    wal_at(config, dir(config), LogKind::Definitions)
}

/// Every record of the log, oldest first, read `page` at a time; none when there is no log.
///
/// # Errors
/// The log cannot be opened or read.
pub fn read(config: &Path, page: Limit) -> Result<Vec<Envelope>> {
    read_at(config, dir(config), LogKind::Definitions, page)
}

/// A sealing log of `kind` in `folder`, for this box's edge.
pub(crate) fn wal_at(config: &Path, folder: PathBuf, kind: LogKind) -> Result<WalConfig> {
    let edge = crate::channels::Channels::load(config)?.edge_id(None)?;
    Ok(crate::at_rest::chosen(WalConfig::builder(
        folder,
        LogId { edge, kind },
        LogMode::Sealing,
        Arc::new(crate::log_view::NoAlarms),
    ))
    .build()?)
}

/// Every record of the log in `folder`, oldest first; none when there is no log.
pub(crate) fn read_at(
    config: &Path,
    folder: PathBuf,
    kind: LogKind,
    page: Limit,
) -> Result<Vec<Envelope>> {
    if !folder.exists() {
        return Ok(Vec::new());
    }
    let reader = WalReader::open_detached(wal_at(config, folder, kind)?)
        .with_context(|| format!("cannot open the {} log", kind.as_str()))?;
    let mut rows = Vec::new();
    let mut after = None;
    loop {
        let batch = reader.rows_since_blocking(after, page)?;
        let Some(last) = batch.last() else { break };
        after = Some(last.id());
        rows.extend(batch);
    }
    Ok(rows)
}

/// Append `records` to the log in `folder` and return once they are durable.
pub(crate) fn seal_at(
    config: &Path,
    folder: PathBuf,
    kind: LogKind,
    records: Vec<Record>,
) -> Result<()> {
    let sealed = (|| {
        std::fs::create_dir_all(&folder)?;
        let wal = wal_at(config, folder, kind)?;
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(async {
            let mut writer = WalWriter::<Sealing>::open(wal).await?;
            let sealed = writer.append(records).await;
            let closed = writer.close().await;
            sealed?;
            closed?;
            anyhow::Ok(())
        })
    })();
    // A full disk is said by this log's owner: an append stores all of the batch or nothing.
    sealed.map_err(|error| {
        crate::run_disk::owned(
            error,
            &format!("{} log", kind.as_str()),
            "nothing of this change was stored; save it again once there is room",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A change that seals nothing opens no writer; one that seals a record opens one.
    #[test]
    fn a_change_that_seals_nothing_opens_no_writer() {
        let dir = tempfile::tempdir().unwrap();
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = opened.clone();
        let log = Writing::at(
            &dir.path().join("channels.toml"),
            dir.path().join("definitions"),
            LogKind::Definitions,
        )
        .appending(Arc::new(move |_, _, _, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        let value = log.seal_if(|| anyhow::Ok((Vec::new(), 7)), |e| e).unwrap();
        assert_eq!(value, 7);
        assert_eq!(
            opened.load(Ordering::SeqCst),
            0,
            "nothing to seal opened a writer"
        );
        assert!(!dir.path().join("definitions").exists());
        let record = Record::of(&kyubi_context::label_record::LabelInForce {
            concept: std::num::NonZeroU32::new(1).unwrap(),
            language: None,
            text: "Temperature".into(),
            source: kyubi_context_contract::LabelSource::Dictionary,
            cause: kyubi_context::label_record::LabelCause::FirstLoad,
            at_ms: 1,
        })
        .unwrap();
        log.seal(vec![record]).unwrap();
        assert_eq!(opened.load(Ordering::SeqCst), 1);
    }
}
