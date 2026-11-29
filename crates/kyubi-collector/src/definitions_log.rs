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
        seal_at(&self.config, self.folder.clone(), self.kind, records).map_err(unavailable)?;
        Ok(value)
    }

    /// Seal a relationship approval before publishing its confirmed set to the collector.
    /// A retry after a failed cache write completes the projection of the same edition.
    ///
    /// # Errors
    /// The previous confirmed set changed, the edition cannot be sealed, or publishing failed.
    pub fn approve_links(
        &self,
        previous: &[kyubi_context::context_mapping::ConfirmedLink],
        next: &[kyubi_context::context_mapping::ConfirmedLink],
        at: kyubi_core::TimestampMs,
    ) -> Result<()> {
        use crate::context_links::{edition_links, read, write};
        use kyubi_context_contract::model_edition::ModelEdition;
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("definitions writer failed"))?;
        let policy = crate::settings::effective(&self.config)?.runtime;
        let store = crate::state::store(&self.config);
        let from = edition_links(previous)?;
        let to = edition_links(next)?;
        let cached = edition_links(&read(&store, policy.runtime_input_max_bytes.get())?)?;
        if cached == to {
            return Ok(());
        }
        anyhow::ensure!(
            cached == from,
            "confirmed relationships changed during approval"
        );
        let page = Limit::new(policy.import_history_scan.get())?;
        let last = latest::<ModelEdition>(&self.config, page)?;
        let before = last.as_ref().map_or_else(
            || {
                let mut seed = kyubi_core::Encoder::new(b"kyubi.model-edition.baseline.v1");
                for link in &from {
                    seed.hash(&link.from).u32(link.kind).hash(&link.to);
                }
                seed.finish()
            },
            |(_, edition)| edition.after,
        );
        if let Some(change) = ModelEdition::between(before, at, &from, &to) {
            // Two consecutive identical effective deltas cannot both apply to a set.
            // Seeing one already sealed means the last write of the derived file failed.
            if !last.is_some_and(|(_, edition)| edition.changes == change.changes) {
                seal_at(
                    &self.config,
                    self.folder.clone(),
                    self.kind,
                    vec![Record::of(&change)?],
                )?;
            }
        }
        write(&store, next)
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

/// Last durable record of the selected kind and its exact definitions-log position.
///
/// # Errors
/// Opening or reading the log failed, or the record could not be decoded.
pub fn latest<T: kyubi_core::RecordKind>(
    config: &Path,
    page: Limit,
) -> Result<Option<(kyubi_core::SeqId, T)>> {
    if !dir(config).try_exists()? {
        return Ok(None);
    }
    let reader = WalReader::open_detached(wal(config)?)?;
    let Some(head) = reader.durable_head()? else {
        return Ok(None);
    };
    let mut end = head.id().get();
    while end > 0 {
        let before = end.saturating_sub(u64::from(page.get()));
        let since = (before > 0)
            .then(|| kyubi_core::SeqId::new(before))
            .transpose()?;
        for row in reader.rows_since_blocking(since, page)?.into_iter().rev() {
            if row.id().get() <= end
                && let Some(value) = row.open::<T>()
            {
                return Ok(Some((row.id(), value?)));
            }
        }
        end = before;
    }
    Ok(None)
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
