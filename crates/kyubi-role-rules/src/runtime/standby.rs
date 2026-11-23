//! `kyubi standby`: the warm standby's commands. `status` reads the copy of the primary's health
//! log (kept current by `kyubi replica import`) and says which fencing number holds the site;
//! `take-over` is the person's hand-over: one number above any seen, sealed in this box's own
//! health log as its first lease, then written to the fence file the write gateway sends with
//! every write (packages refuse the lower number from then on). Nothing here takes over by
//! itself: a stale lease without a person is an alarm, never a takeover.
use kyubi_collector::log_view;
use kyubi_core::{Limit, LogId, LogKind, LogStore as _, Record, RowReader as _, SeqId};
use kyubi_health::record::{HealthEvent, LeaseRenewed};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::path::Path;
use std::sync::Arc;

/// What the copy says: the highest fencing number, who held it and when (their clock, shown).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub fence: u64,
    pub holder: Option<String>,
    pub at_ms: Option<i64>,
    pub records: u64,
}

fn copy_reader(copy: &Path, owners: &kyubi_core::KindOwners) -> anyhow::Result<WalReader> {
    let manifest = log_view::manifest_of(copy)?;
    if manifest.mode == LogMode::Import {
        let config = kyubi_collector::at_rest::chosen(WalConfig::builder(
            copy,
            manifest.log,
            LogMode::Import,
            Arc::new(log_view::NoAlarms),
        ))
        .owners(owners.clone())
        .build()?;
        Ok(WalReader::open_replica(config)?)
    } else {
        log_view::open(copy, owners)
    }
}

/// Reads every lease in the copy.
pub(crate) async fn held(
    copy: &Path,
    page: Limit,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<Held> {
    let reader = copy_reader(copy, owners)?;
    let mut held = Held::default();
    let mut position: Option<SeqId> = None;
    loop {
        let rows = reader.rows_since(position, page).await?;
        let Some(last) = rows.last() else { break };
        position = Some(last.id());
        for row in &rows {
            held.records += 1;
            if let Some(Ok(lease)) = row.record().open::<LeaseRenewed>()
                && lease.fence >= held.fence
            {
                held.fence = lease.fence;
                held.holder = Some(lease.holder);
                held.at_ms = Some(lease.at_ms);
            }
        }
    }
    Ok(held)
}

/// This box's fencing number, from its fence file (0 when there is none yet).
pub(crate) fn own_fence(file: &Path) -> anyhow::Result<u64> {
    match std::fs::read_to_string(file) {
        Ok(text) => text
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("{} does not hold a number", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(anyhow::anyhow!("{}: {e}", file.display())),
    }
}

pub(crate) fn status(
    config: &Path,
    copy: &Path,
    fence_file: &Path,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let page = super::Settings::load(config)?.reads.page();
    let held = runtime.block_on(held(copy, page, owners))?;
    let own = own_fence(fence_file)?;
    match &held.holder {
        Some(holder) => println!(
            "The site is held by {holder} with fencing number {} (its last lease in the copy, its own clock: {}); {} records in the copy.",
            held.fence,
            held.at_ms
                .map_or_else(String::new, |at| log_view::time_text(
                    kyubi_core::TimestampMs::new(at)
                )),
            held.records
        ),
        None => println!("No lease in the copy yet ({} records).", held.records),
    }
    println!(
        "This box: fencing number {own}{}.",
        if own > held.fence {
            ", above the copy's: this box holds the site"
        } else {
            ""
        }
    );
    Ok(())
}

/// The hand-over: one above any number seen, sealed, then written to the fence file.
pub(crate) async fn take_over(
    config: &Path,
    copy: &Path,
    fence_file: &Path,
    by: &str,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<u64> {
    anyhow::ensure!(!by.trim().is_empty(), "say who hands over (--by)");
    let page = super::Settings::load(config)?.reads.page();
    let held = held(copy, page, owners).await?;
    let own = own_fence(fence_file)?;
    let fence = held.fence.max(own).saturating_add(1);
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    let dir = super::host::dir(config).join("health");
    std::fs::create_dir_all(&dir)?;
    let wal = kyubi_collector::at_rest::chosen(WalConfig::builder(
        &dir,
        LogId {
            edge: edge.clone(),
            kind: LogKind::Derived,
        },
        LogMode::Sealing,
        Arc::new(log_view::NoAlarms),
    ))
    .owners(owners.clone())
    .build()?;
    let mut writer = WalWriter::<Sealing>::open(wal).await?;
    let at_ms = log_view::now().get();
    writer
        .append(vec![
            Record::of(&HealthEvent {
                watch: "standby".into(),
                said: format!(
                    "took over with fencing number {fence} from {} (number {}), handed over by {by}",
                    held.holder.as_deref().unwrap_or("no primary seen"),
                    held.fence
                ),
                measured: None,
                at_ms,
            })?,
            Record::of(&LeaseRenewed { fence, holder: edge.to_string(), at_ms })?,
        ])
        .await?;
    writer.record_acked_head().await?;
    writer.close().await?;
    kyubi_fs::save(fence_file, fence.to_string().as_bytes())?;
    Ok(fence)
}

pub(crate) fn take_over_command(
    config: &Path,
    copy: &Path,
    fence_file: &Path,
    by: &str,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fence = runtime.block_on(take_over(config, copy, fence_file, by, owners))?;
    println!(
        "This box holds the site with fencing number {fence}. Restart its write gateway so its writes carry the number; packages refuse the old primary's from now on."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::EdgeId;

    fn owners() -> kyubi_core::KindOwners {
        Arc::new(kyubi_health::record::owners())
    }

    fn config(dir: &Path, edge: &str) -> std::path::PathBuf {
        let path = dir.join("channels.toml");
        std::fs::write(
            &path,
            format!(
                "[edge]\nid='{edge}'\nstate_dir={:?}\nlog_dir={:?}\n",
                dir.join("state").display().to_string(),
                dir.join("log").display().to_string()
            ),
        )
        .unwrap();
        path
    }

    /// The primary's health log as the copy holds it: leases with `fences`.
    async fn primary_copy(dir: &Path, fences: &[u64]) {
        let wal = WalConfig::builder(
            dir,
            LogId {
                edge: EdgeId::new("box-a").unwrap(),
                kind: LogKind::Derived,
            },
            LogMode::Sealing,
            Arc::new(log_view::NoAlarms),
        )
        .owners(owners())
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(wal).await.unwrap();
        let leases = fences
            .iter()
            .map(|&fence| {
                Record::of(&LeaseRenewed {
                    fence,
                    holder: "box-a".into(),
                    at_ms: 1,
                })
                .unwrap()
            })
            .collect();
        writer.append(leases).await.unwrap();
        writer.record_acked_head().await.unwrap();
        writer.close().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_hand_over_takes_one_number_above_any_seen_seals_it_then_puts_it_in_force() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        primary_copy(&copy, &[3, 3, 3]).await;
        let standby = dir.path().join("b");
        std::fs::create_dir_all(&standby).unwrap();
        let config = config(&standby, "box-b");
        let fence_file = standby.join("fence");
        let page = Limit::new(2).unwrap();
        let seen = held(&copy, page, &owners()).await.unwrap();
        assert_eq!(
            (seen.fence, seen.holder.as_deref(), seen.records),
            (3, Some("box-a"), 3)
        );
        // Nobody named: refused, nothing written.
        assert!(
            take_over(&config, &copy, &fence_file, " ", &owners())
                .await
                .is_err()
        );
        assert!(!fence_file.exists());
        assert_eq!(
            take_over(&config, &copy, &fence_file, "night shift", &owners())
                .await
                .unwrap(),
            4
        );
        assert_eq!(own_fence(&fence_file).unwrap(), 4);
        // Sealed in this box's own health log: the takeover said, and its first lease.
        let own = super::super::host::dir(&config).join("health");
        let sealed = held(&own, page, &owners()).await.unwrap();
        assert_eq!((sealed.fence, sealed.holder.as_deref()), (4, Some("box-b")));
        // A second hand-over goes above this box's own number too, never back.
        assert_eq!(
            take_over(&config, &copy, &fence_file, "night shift", &owners())
                .await
                .unwrap(),
            5
        );
        // A fence file that does not hold a number is never guessed over.
        std::fs::write(&fence_file, "five").unwrap();
        assert!(
            take_over(&config, &copy, &fence_file, "night shift", &owners())
                .await
                .is_err()
        );
    }
}
