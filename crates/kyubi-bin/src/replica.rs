//! Local-only composition: import sealed evidence, or start publishing alone.
use std::{
    future::poll_fn,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, ensure};
use kyubi_core::configuration::ConfigurationPolicy;
use kyubi_core::{Alarm, AlarmSink, ImportReceipt, LogImport as _, LogReplay as _, SeqId};
use kyubi_wal::{Importing, LogMode, WalConfig, WalReader, WalWriter};
use tokio_util::sync::CancellationToken;

struct ImportAlarms;
impl AlarmSink for ImportAlarms {
    fn raise(&self, alarm: Alarm) {
        tracing::error!(?alarm, "replica import alarm");
    }
}

fn policy(config: &Path) -> anyhow::Result<ConfigurationPolicy> {
    if config.try_exists()? {
        crate::channels::Channels::load(config)?;
        Ok(
            crate::settings::existing(config)?
                .map_or_else(crate::settings::bootstrap, |s| s.policy),
        )
    } else {
        Ok(crate::settings::bootstrap())
    }
}

/// Resolve existing ancestors too, so aliases cannot share publisher positions.
fn resolved(path: &Path) -> anyhow::Result<PathBuf> {
    if path.try_exists()? {
        return Ok(path.canonicalize()?);
    }
    let absolute = std::path::absolute(path)?;
    let parent = absolute
        .parent()
        .context("path needs an existing ancestor")?;
    Ok(resolved(parent)?.join(absolute.file_name().context("path needs a name")?))
}

fn acknowledged(
    dir: &Path,
    policy: ConfigurationPolicy,
    replica: bool,
) -> anyhow::Result<WalReader> {
    crate::workspace_context::check_wal_filesystem(dir)?;
    let manifest = crate::log_view::manifest_of(dir)?;
    ensure!(
        !replica || manifest.mode == LogMode::Import,
        "publishing requires an import-mode replica"
    );
    let reader = if replica {
        let config = WalConfig::builder(dir, manifest.log, LogMode::Import, Arc::new(ImportAlarms))
            .policy(policy.storage)
            .build()?;
        WalReader::open_replica(config)?
    } else {
        crate::log_view::open_with_policy(dir, policy.storage)?
    };
    ensure!(
        reader.acked_head()?.is_some(),
        "ACKED is required before importing or publishing evidence"
    );
    Ok(reader)
}

pub(crate) fn open(dir: &Path, policy: ConfigurationPolicy) -> anyhow::Result<WalReader> {
    acknowledged(dir, policy, true)
}

pub(crate) fn import_command(config: &Path, from: &Path, to: &Path) -> anyhow::Result<()> {
    let policy = policy(config)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let receipt = runtime.block_on(import(from, to, policy, Arc::new(ImportAlarms)))?;
    println!(
        "Replica: {} imported, {} already present; head {:?}",
        receipt.imported, receipt.already_present, receipt.head
    );
    Ok(())
}

pub(crate) async fn import(
    from: &Path,
    to: &Path,
    policy: ConfigurationPolicy,
    alarms: Arc<dyn AlarmSink>,
) -> anyhow::Result<ImportReceipt> {
    let source = acknowledged(from, policy, false)?;
    let source_dir = from.canonicalize()?;
    let destination = resolved(to)?;
    ensure!(
        !destination.starts_with(&source_dir) && !source_dir.starts_with(&destination),
        "source and replica directories must be separate"
    );
    let head = source.acked_head()?.context("source has no ACKED head")?;
    let config = WalConfig::builder(&destination, source.log().clone(), LogMode::Import, alarms)
        .policy(policy.storage)
        .max_batch_bytes(policy.runtime.telemetry_batch_bytes.get())
        .build()?;
    let max_bytes = config.max_batch_bytes();
    let mut writer = WalWriter::<Importing>::open(config).await?;
    let mut stream = source.replay(SeqId::FIRST);
    let mut batch = Vec::new();
    let mut bytes = 0usize;
    let mut receipt = ImportReceipt {
        imported: 0,
        already_present: 0,
        head: writer.head(),
    };
    let mut copied = None;
    while let Some(envelope) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        let envelope = envelope?;
        if envelope.id() > head.id() {
            break;
        }
        let size = kyubi_wal::framed_len(envelope.record());
        ensure!(
            size <= max_bytes,
            "sealed envelope exceeds configured import batch bytes"
        );
        if !batch.is_empty()
            && (batch.len() >= policy.storage.batch_records.get()
                || bytes.saturating_add(size) > max_bytes)
        {
            let part = writer.import(std::mem::take(&mut batch)).await?;
            receipt.imported += part.imported;
            receipt.already_present += part.already_present;
            receipt.head = part.head;
            bytes = 0;
        }
        copied = Some(kyubi_core::ChainHead::new(envelope.id(), *envelope.hash()));
        bytes += size;
        batch.push(envelope);
    }
    ensure!(
        copied == Some(head),
        "source did not replay its captured ACKED head"
    );
    if !batch.is_empty() {
        let part = writer.import(batch).await?;
        receipt.imported += part.imported;
        receipt.already_present += part.already_present;
        receipt.head = part.head;
    }
    writer.close().await?;
    Ok(receipt)
}

pub(crate) fn run_command(
    config: &Path,
    directory: &Path,
    credentials: Arc<dyn kyubi_core::credentials::CredentialProvider>,
) -> anyhow::Result<()> {
    let policy = policy(config)?;
    let reader = open(directory, policy)?;
    let channels = crate::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    ensure!(
        reader.log() == &kyubi_core::LogId::raw(edge.clone()),
        "replica log must match the configured collector raw log"
    );
    let mut face_config = channels
        .kokonoe
        .clone()
        .context("no enabled Kokonoe faces configured")?;
    ensure!(
        face_config.json || face_config.sparkplug.is_some(),
        "no enabled Kokonoe faces configured"
    );
    let positions = positions(config, directory)?;
    // A replica must not evict the plant's MQTT session when both are publishing.
    use sha2::{Digest as _, Sha256};
    let identity = kyubi_core::Hash32::from_bytes(
        Sha256::digest(positions.as_os_str().as_encoded_bytes()).into(),
    );
    face_config.client_id = Some(format!(
        "{}-replica-{identity}",
        face_config.client_id.as_deref().unwrap_or(edge.as_str())
    ));
    let pinned = crate::run_kokonoe::Pinned::capture_startup(
        &face_config,
        &channels,
        &crate::workspace::sources(&channels),
        &edge,
        config,
    )
    .with_credentials(credentials)?
    .with_policy(policy.publishing)
    .with_positions(positions.clone());
    // Existing file lock prevents two replay processes racing the same positions.
    let _lock = crate::mapping_export::lock_destination(&positions.join("publisher"))?;
    let prepared = pinned.build(Arc::default())?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let stop = CancellationToken::new();
        let signal = tokio::spawn(crate::run::stop_on_signal(stop.clone()));
        let faces = crate::run_kokonoe::KokonoeTasks::spawn(prepared, &reader);
        println!(
            "Publishing verified replica {}; positions {}. Ctrl+C stops publishing.",
            directory.display(),
            positions.display()
        );
        stop.cancelled().await;
        let reports = faces.finish().await;
        signal.abort();
        ensure!(
            reports.iter().all(|(_, report)| report
                .as_ref()
                .is_some_and(|r| r.drained && r.offline_acked)),
            "one or more Kokonoe faces did not drain and acknowledge shutdown"
        );
        Ok(())
    })
}

fn positions(config: &Path, replica: &Path) -> anyhow::Result<PathBuf> {
    let plant = resolved(&crate::state::dir(config).join(crate::run_kokonoe::DIR))?;
    let positions = resolved(&replica.join(crate::run_kokonoe::DIR))?;
    ensure!(
        !positions.starts_with(&plant) && !plant.starts_with(&positions),
        "replica publish positions must be separate from plant positions"
    );
    std::fs::create_dir_all(&positions)?;
    Ok(positions)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn replica_positions_are_isolated_and_cannot_alias_plant_positions() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("plant");
        std::fs::create_dir_all(state.join(crate::run_kokonoe::DIR)).unwrap();
        let config = root.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = 'e'\nstate_dir = {:?}\n",
                state.to_string_lossy()
            ),
        )
        .unwrap();
        let sentinel = state.join(crate::run_kokonoe::DIR).join("json.position");
        std::fs::write(&sentinel, b"plant cursor").unwrap();
        let replica = root.path().join("replica");
        let directory = positions(&config, &replica).unwrap();
        assert_eq!(
            directory,
            resolved(&replica.join(crate::run_kokonoe::DIR)).unwrap()
        );
        assert_ne!(
            directory,
            resolved(&state.join(crate::run_kokonoe::DIR)).unwrap()
        );
        assert!(positions(&config, &state).is_err());
        assert!(positions(&config, &state.join(crate::run_kokonoe::DIR)).is_err());
        assert_eq!(std::fs::read(sentinel).unwrap(), b"plant cursor");
    }
}
