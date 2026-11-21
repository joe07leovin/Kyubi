//! The site's definitions log: the sealed versions of what people define (rules, custom
//! schemas), beside the state store. Readers replay it; every change is appended here, one
//! writer at a time in this process.

use anyhow::{Context as _, Result};
use kyubi_core::{Envelope, Limit, LogId, LogKind, LogStore as _, Record};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One change is sealed at a time in this process, so a check and its record see one log.
pub static WRITING: Mutex<()> = Mutex::new(());

/// The log's folder.
pub fn dir(config: &Path) -> PathBuf {
    crate::state::store(config).with_file_name("definitions")
}

/// The log's configuration.
///
/// # Errors
/// The edge id cannot be read.
pub fn wal(config: &Path) -> Result<WalConfig> {
    let edge = crate::channels::Channels::load(config)?.edge_id(None)?;
    Ok(WalConfig::builder(
        dir(config),
        LogId {
            edge,
            kind: LogKind::Definitions,
        },
        LogMode::Sealing,
        Arc::new(crate::log_view::NoAlarms),
    )
    .build()?)
}

/// Every record of the log, oldest first, read `page` at a time; none when there is no log.
///
/// # Errors
/// The log cannot be opened or read.
pub fn read(config: &Path, page: Limit) -> Result<Vec<Envelope>> {
    if !dir(config).exists() {
        return Ok(Vec::new());
    }
    let reader =
        WalReader::open_detached(wal(config)?).context("cannot open the definitions log")?;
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

/// Append `records` and return once they are durable. The caller holds [`WRITING`] across its
/// check and this call.
///
/// # Errors
/// The log cannot be opened or written.
pub fn seal(config: &Path, records: Vec<Record>) -> Result<()> {
    std::fs::create_dir_all(dir(config))?;
    let wal = wal(config)?;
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
