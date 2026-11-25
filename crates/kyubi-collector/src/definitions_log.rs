//! The site's definitions log: the sealed versions of what people define (rules, custom
//! schemas), beside the state store. Readers replay it; every change is appended here, one
//! writer at a time in this process.

use anyhow::{Context as _, Result};
use kyubi_core::{Envelope, Limit, LogId, LogKind, LogStore as _, Record};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One serialized writer for the site's definitions.
pub fn writing(config: &Path) -> kyubi_site_log::Writing {
    writer_at(config, dir(config), LogKind::Definitions)
}

pub(crate) fn writer_at(config: &Path, folder: PathBuf, kind: LogKind) -> kyubi_site_log::Writing {
    let path = config.to_owned();
    kyubi_site_log::Writing::new(config, kind, move |records| {
        seal_at(&path, folder.clone(), kind, records)
    })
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
