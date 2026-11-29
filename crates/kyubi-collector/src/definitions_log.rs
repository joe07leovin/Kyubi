//! The site's definitions log: the sealed versions of what people define (rules, custom
//! schemas), beside the state store. Readers replay it; every change is appended here, one
//! writer at a time in this process.

use anyhow::{Context as _, Result};
use kyubi_core::{Envelope, Limit, LogId, LogKind, LogStore as _, Record};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A log beside the state store that one change at a time is sealed into: the handle owns the
/// lock, so a check and its records see one log. Built once per log and passed to its writers.
pub struct Writing {
    config: PathBuf,
    folder: PathBuf,
    kind: LogKind,
    lock: Mutex<()>,
}

impl Writing {
    /// The site's definitions log for the configuration `config`.
    pub fn definitions(config: &Path) -> Self {
        Self::at(config, dir(config), LogKind::Definitions)
    }

    pub(crate) fn at(config: &Path, folder: PathBuf, kind: LogKind) -> Self {
        Self {
            config: config.to_owned(),
            folder,
            kind,
            lock: Mutex::new(()),
        }
    }

    /// The configuration the log belongs to.
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// Run `change` (its check and the records it makes) while no other change of this log
    /// runs, and seal the records it returns; `unavailable` says a log that cannot be written.
    /// "No other change" holds across every handle of this log in this process and across
    /// processes: an OS file lock beside the log is held from the check to the durable append.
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
        // One writer for this log on this machine, whichever handle or process asks.
        let _writer = match std::fs::create_dir_all(self.folder.parent().unwrap_or(&self.folder))
            .and_then(|()| kyubi_fs::FileLease::wait(&self.folder))
            .with_context(|| format!("the {} log's writer lock", self.kind.as_str()))
        {
            Ok(writer) => writer,
            Err(e) => return Err(unavailable(e)),
        };
        let (records, value) = change()?;
        // A change that seals nothing (already sealed) writes nothing.
        if !records.is_empty()
            && let Err(e) = seal_at(&self.config, self.folder.clone(), self.kind, records)
        {
            return Err(unavailable(e));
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

/// The log's folder.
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

/// Every record of the log, oldest first, handed to `each` one page (`page` records) at a time
/// and never held whole; none when there is no log. `each` stops the reading by returning false.
///
/// # Errors
/// The log cannot be opened or read, or `each` fails.
pub fn for_each_page(
    config: &Path,
    page: Limit,
    each: impl FnMut(&[Envelope]) -> Result<bool>,
) -> Result<()> {
    for_each_page_after(config, None, page, each)
}

/// [`for_each_page`], starting after record `after` (the records a reader has already seen).
///
/// # Errors
/// The log cannot be opened or read, or `each` fails.
pub fn for_each_page_after(
    config: &Path,
    after: Option<kyubi_core::SeqId>,
    page: Limit,
    mut each: impl FnMut(&[Envelope]) -> Result<bool>,
) -> Result<()> {
    let folder = dir(config);
    if !folder.exists() {
        return Ok(());
    }
    let kind = LogKind::Definitions;
    let reader = WalReader::open_detached(wal_at(config, folder, kind)?)
        .with_context(|| format!("cannot open the {} log", kind.as_str()))?;
    let mut after = after;
    loop {
        let batch = reader.rows_since_blocking(after, page)?;
        let Some(last) = batch.last() else { break };
        after = Some(last.id());
        if !each(&batch)? {
            break;
        }
    }
    Ok(())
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
    std::fs::create_dir_all(&folder)?;
    let wal = wal_at(config, folder, kind)?;
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let mut writer = WalWriter::<Sealing>::open(wal).await?;
        let sealed = writer.append(records).await;
        let closed = writer.close().await;
        sealed?;
        closed?;
        Ok(())
    })
}
