//! Local-only composition: import sealed evidence, or start publishing alone.
use std::{
    future::poll_fn,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, ensure};
use kyubi_adapter_contract::configuration::ConfigurationPolicy;
use kyubi_core::{Alarm, AlarmSink, ImportReceipt, LogImport as _, LogReplay as _, SeqId};
use kyubi_wal::{Importing, LogMode, WalConfig, WalReader, WalWriter};
use tokio_util::sync::CancellationToken;

pub(crate) struct ImportAlarms;
impl AlarmSink for ImportAlarms {
    fn raise(&self, alarm: Alarm) {
        tracing::error!(?alarm, "replica import alarm");
    }
}

fn policy(config: &Path) -> anyhow::Result<ConfigurationPolicy> {
    if config.try_exists()? {
        kyubi_collector::channels::Channels::load(config)?;
        Ok(kyubi_collector::settings::existing(config)?
            .map_or_else(kyubi_collector::settings::bootstrap, |s| s.policy))
    } else {
        Ok(kyubi_collector::settings::bootstrap())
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
    check: &dyn Fn(&Path) -> anyhow::Result<String>,
    dir: &Path,
    policy: ConfigurationPolicy,
    replica: bool,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<WalReader> {
    check(dir)?;
    let manifest = kyubi_collector::log_view::manifest_of(dir)?;
    ensure!(
        !replica || manifest.mode == LogMode::Import,
        "publishing requires an import-mode replica"
    );
    let reader = if replica {
        let config = WalConfig::builder(dir, manifest.log, LogMode::Import, Arc::new(ImportAlarms))
            .sealed()
            .policy(policy.storage)
            .owners(owners.clone())
            .build()?;
        WalReader::open_replica(config)?
    } else {
        kyubi_collector::log_view::open_with_policy(dir, policy.storage, owners)?
    };
    ensure!(
        reader.acked_head()?.is_some(),
        "ACKED is required before importing or publishing evidence"
    );
    Ok(reader)
}

pub(crate) fn open(
    check: &dyn Fn(&Path) -> anyhow::Result<String>,
    dir: &Path,
    policy: ConfigurationPolicy,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<WalReader> {
    acknowledged(check, dir, policy, true, owners)
}

pub(crate) fn import_command(
    host: &dyn kyubi_role_interface::Launch,
    config: &Path,
    from: &Path,
    to: &Path,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let policy = policy(config)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let receipt = runtime.block_on(import(
        &|p| host.check_filesystem(p),
        from,
        to,
        policy,
        Arc::new(ImportAlarms),
        owners,
    ))?;
    println!(
        "Replica: {} imported, {} already present; head {:?}",
        receipt.imported, receipt.already_present, receipt.head
    );
    Ok(())
}

pub(crate) async fn import(
    check: &dyn Fn(&Path) -> anyhow::Result<String>,
    from: &Path,
    to: &Path,
    policy: ConfigurationPolicy,
    alarms: Arc<dyn AlarmSink>,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<ImportReceipt> {
    let source = acknowledged(check, from, policy, false, owners)?;
    let source_dir = from.canonicalize()?;
    let destination = resolved(to)?;
    ensure!(
        !destination.starts_with(&source_dir) && !source_dir.starts_with(&destination),
        "source and replica directories must be separate"
    );
    let head = source.acked_head()?.context("source has no ACKED head")?;
    let config = WalConfig::builder(&destination, source.log().clone(), LogMode::Import, alarms)
        .sealed()
        .policy(policy.storage)
        .owners(owners.clone())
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
        let size = kyubi_wal::framed_len(envelope.record()) + envelope.stored_size()
            - kyubi_core::Envelope::stored_len(envelope.record());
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
    host: &dyn kyubi_role_interface::Launch,
    config: &Path,
    directory: &Path,
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let policy = policy(config)?;
    let reader = open(&|p| host.check_filesystem(p), directory, policy, owners)?;
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    ensure!(
        reader.log() == &kyubi_core::LogId::raw(edge.clone()),
        "replica log must match the configured collector raw log"
    );
    let face_config = channels
        .kokonoe
        .clone()
        .context("No enabled installed destinations configured")?;
    let positions = positions(config, directory)?;
    let pinned = kyubi_collector::run_kokonoe::Pinned::capture(
        &face_config,
        &channels,
        &kyubi_collector::workspace::sources(&channels),
        &edge,
        config,
        owners,
    )?
    .with_credentials(credentials)?
    .with_policy(policy.publishing)
    .with_positions(positions.clone());
    // Existing file lock prevents two replay processes racing the same positions.
    let _lock = kyubi_collector::files::lock_destination(&positions.join("publisher"))?;
    let prepared = pinned.build()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let stop = CancellationToken::new();
        let signal = tokio::spawn(host.stop_on_signal(stop.clone()));
        let faces = kyubi_collector::run_kokonoe::KokonoeTasks::spawn(prepared, &reader);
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
    let plant =
        resolved(&kyubi_collector::state::dir(config).join(kyubi_collector::run_kokonoe::DIR))?;
    let positions = resolved(&replica.join(kyubi_collector::run_kokonoe::DIR))?;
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
    use kyubi_wal::Sealing;

    #[test]
    fn replica_positions_are_isolated_and_cannot_alias_plant_positions() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("plant");
        std::fs::create_dir_all(state.join(kyubi_collector::run_kokonoe::DIR)).unwrap();
        let config = root.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = 'e'\nstate_dir = {:?}\n",
                state.to_string_lossy()
            ),
        )
        .unwrap();
        let sentinel = state
            .join(kyubi_collector::run_kokonoe::DIR)
            .join("json.position");
        std::fs::write(&sentinel, b"plant cursor").unwrap();
        let replica = root.path().join("replica");
        let directory = positions(&config, &replica).unwrap();
        assert_eq!(
            directory,
            resolved(&replica.join(kyubi_collector::run_kokonoe::DIR)).unwrap()
        );
        assert_ne!(
            directory,
            resolved(&state.join(kyubi_collector::run_kokonoe::DIR)).unwrap()
        );
        assert!(positions(&config, &state).is_err());
        assert!(positions(&config, &state.join(kyubi_collector::run_kokonoe::DIR)).is_err());
        assert_eq!(std::fs::read(sentinel).unwrap(), b"plant cursor");
    }

    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, LogId, LogStore as _, MonoNs, Payload, PayloadEncoding,
        RawReading, Record, RunId, SourceChannel, TimestampMs,
    };

    fn edge() -> EdgeId {
        EdgeId::new("e").unwrap()
    }

    fn raw_log() -> LogId {
        LogId::raw(edge())
    }

    fn quiet() -> Arc<dyn AlarmSink> {
        Arc::new(kyubi_core::testing::RecordingAlarms::new())
    }

    fn channel(tag: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(format!("ns=2;s={tag}")).unwrap(),
            encoding: PayloadEncoding::U8,
        }
    }

    fn reading(c: &SourceChannel, t: i64) -> Record {
        Record::RawPayload(RawReading {
            channel: c.clone(),
            payload: Payload::from(vec![u8::try_from(t % 200).unwrap()]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(t),
            t_mono: MonoNs::new(u64::try_from(t).unwrap()),
            t_origin: Some(TimestampMs::new(t)),
            source_id: None,
            source_quality: None,
            late: None,
        })
    }

    async fn open_log(dir: &Path) -> WalWriter<Sealing> {
        let config = WalConfig::builder(dir, raw_log(), LogMode::Sealing, quiet())
            .plaintext("test fixture")
            .build()
            .unwrap();
        WalWriter::<Sealing>::open(config).await.unwrap()
    }

    #[tokio::test]
    async fn replica_startup_refuses_missing_acked_and_damaged_segments_without_repair() {
        let source = tempfile::tempdir().unwrap();
        let mut wal = open_log(source.path()).await;
        wal.append(vec![reading(&channel("A"), 1)]).await.unwrap();
        wal.close().await.unwrap();
        let policy = kyubi_collector::settings::bootstrap();
        for damage in ["missing ACKED", "tampered segment", "incomplete tail"] {
            let destination = tempfile::tempdir().unwrap();
            crate::replica::import(
                &|_| Ok(String::new()),
                source.path(),
                destination.path(),
                policy,
                quiet(),
                &Default::default(),
            )
            .await
            .unwrap();
            let acked = destination.path().join(kyubi_wal::names::ACKED_FILE);
            let segment = destination
                .path()
                .join(kyubi_wal::names::segment_file_name(SeqId::FIRST));
            match damage {
                "missing ACKED" => std::fs::remove_file(acked).unwrap(),
                "tampered segment" => {
                    let mut bytes = std::fs::read(&segment).unwrap();
                    *bytes.last_mut().unwrap() ^= 1;
                    std::fs::write(&segment, bytes).unwrap();
                }
                _ => {
                    use std::io::Write as _;
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(&segment)
                        .unwrap()
                        .write_all(b"incomplete")
                        .unwrap();
                }
            }
            let snapshot = || -> std::collections::BTreeMap<_, _> {
                std::fs::read_dir(destination.path())
                    .unwrap()
                    .map(|entry| {
                        let path = entry.unwrap().path();
                        (path.clone(), std::fs::read(path).unwrap())
                    })
                    .collect()
            };
            let before = snapshot();
            assert!(
                crate::replica::open(
                    &|_| Ok(String::new()),
                    destination.path(),
                    policy,
                    &Default::default()
                )
                .is_err(),
                "{damage}"
            );
            assert_eq!(before, snapshot(), "read-only startup repaired {damage}");
        }
    }

    #[tokio::test]
    async fn local_replica_import_refuses_and_alarms_a_fork() {
        let destination = tempfile::tempdir().unwrap();
        let policy = kyubi_collector::settings::bootstrap();
        let alarms = Arc::new(kyubi_core::testing::RecordingAlarms::new());
        for value in [1, 2] {
            let source = tempfile::tempdir().unwrap();
            let mut wal = open_log(source.path()).await;
            wal.append(vec![reading(&channel("A"), value)])
                .await
                .unwrap();
            wal.close().await.unwrap();
            let result = crate::replica::import(
                &|_| Ok(String::new()),
                source.path(),
                destination.path(),
                policy,
                alarms.clone(),
                &Default::default(),
            )
            .await;
            if value == 1 {
                assert_eq!(result.unwrap().imported, 1);
            } else {
                assert!(result.is_err());
                assert!(
                    alarms
                        .alarms()
                        .iter()
                        .any(|a| matches!(a.kind, kyubi_core::AlarmKind::Fork { .. }))
                );
            }
        }
        assert_eq!(
            crate::replica::open(
                &|_| Ok(String::new()),
                destination.path(),
                policy,
                &Default::default()
            )
            .unwrap()
            .head()
            .unwrap()
            .id(),
            SeqId::FIRST
        );
    }

    #[tokio::test]
    async fn replica_publish_and_import_stop_at_the_acknowledged_head() {
        use kyubi_core::LogImport as _;
        let source = tempfile::tempdir().unwrap();
        let replica = tempfile::tempdir().unwrap();
        let mut wal = open_log(source.path()).await;
        let first = wal.append(vec![reading(&channel("A"), 1)]).await.unwrap();
        wal.record_acked_head().await.unwrap();
        let acked = std::fs::read(source.path().join(kyubi_wal::names::ACKED_FILE)).unwrap();
        let tail = wal.append(vec![reading(&channel("A"), 99)]).await.unwrap();
        wal.close().await.unwrap();
        std::fs::write(source.path().join(kyubi_wal::names::ACKED_FILE), &acked).unwrap();
        let policy = kyubi_collector::settings::bootstrap();
        assert_eq!(
            crate::replica::import(
                &|_| Ok(String::new()),
                source.path(),
                replica.path(),
                policy,
                quiet(),
                &Default::default()
            )
            .await
            .unwrap()
            .imported,
            1
        );
        let mut imported = kyubi_wal::WalWriter::<kyubi_wal::Importing>::open(
            WalConfig::builder(replica.path(), raw_log(), LogMode::Import, quiet())
                .plaintext("test fixture")
                .build()
                .unwrap(),
        )
        .await
        .unwrap();
        imported.import(tail).await.unwrap();
        imported.close().await.unwrap();
        std::fs::write(replica.path().join(kyubi_wal::names::ACKED_FILE), acked).unwrap();
        let reader = crate::replica::open(
            &|_| Ok(String::new()),
            replica.path(),
            policy,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(reader.head().unwrap().id(), first[0].id());
    }
}
