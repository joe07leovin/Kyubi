//! `kyubi standby`: the warm standby's commands. `status` reads the copy of the primary's health
//! log (kept current by `kyubi replica import`) and shows its last recorded ownership claim.
//! A takeover requires independently verified site exclusion before any ownership publication.
//! Local counters order attempts on one disk; they cannot exclude a writer on another disk.
use crate::{ExclusionRequest, SiteVerifier};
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
    // Decimal u64 plus CRLF is a format bound, not deployment policy.
    let bound = std::num::NonZeroUsize::new(u64::MAX.to_string().len() + "\r\n".len())
        .ok_or_else(|| anyhow::anyhow!("invalid fencing format bound"))?;
    match kyubi_fs::read_bounded(file, bound) {
        Ok(bytes) => std::str::from_utf8(&bytes)?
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
            "Last recorded ownership claim: {holder}, fencing number {} (its last lease in the copy, its own clock: {}); {} records in the copy.",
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
        "This box: local fencing number {own}. These records do not prove current site exclusion."
    );
    Ok(())
}

/// Verify exclusion first; only then seal the evidence and publish a local generation.
pub(crate) async fn take_over(
    config: &Path,
    copy: &Path,
    fence_file: &Path,
    by: &str,
    owners: &kyubi_core::KindOwners,
    verifier: Option<&dyn SiteVerifier>,
) -> anyhow::Result<u64> {
    anyhow::ensure!(!by.trim().is_empty(), "say who hands over (--by)");
    let verifier = verifier.ok_or_else(|| anyhow::anyhow!(
        "takeover refused: configure a site exclusion verifier; a local counter cannot exclude another writer"
    ))?;
    // This lease only serializes this disk's handovers. It is never site exclusion evidence.
    let _local = kyubi_fs::FileLease::acquire(fence_file)?;
    let page = super::Settings::load(config)?.reads.page();
    let held = held(copy, page, owners).await?;
    let own = own_fence(fence_file)?;
    // A crash may seal the handover before its local counter is published. Include that
    // sealed generation, too, so a restarted command cannot reuse its verified transition.
    let dir = super::host::dir(config).join("health");
    let sealed = if dir.try_exists()? {
        self::held(&dir, page, owners).await?.fence
    } else {
        0
    };
    let fence = held
        .fence
        .max(own)
        .max(sealed)
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("fencing generation exhausted"))?;
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    let request = ExclusionRequest {
        previous_owner: held.holder.clone(),
        next_owner: edge.to_string(),
        fence,
    };
    let proof = verifier.verify(&request).await.map_err(|error| {
        anyhow::anyhow!("takeover refused: site exclusion could not be verified: {error}")
    })?;
    proof.check(&request).map_err(anyhow::Error::msg)?;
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
                    "verified takeover with fencing number {fence} from {} (number {}), handed over by {by}; exclusion evidence: {}",
                    held.holder.as_deref().unwrap_or("no primary seen"),
                    held.fence,
                    proof.evidence,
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
    verifier: Option<&dyn SiteVerifier>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fence = runtime.block_on(take_over(config, copy, fence_file, by, owners, verifier))?;
    println!(
        "Site exclusion verified and recorded with fencing number {fence}. Keep that exclusion enforced; local package counters alone do not exclude another machine. Restart this box's write gateway to carry the recorded number."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::EdgeId;

    // Only a test fixture. Production has no verifier until the site supplies one.
    struct Confirmed;
    impl SiteVerifier for Confirmed {
        fn verify<'a>(
            &'a self,
            request: &'a ExclusionRequest,
        ) -> kyubi_core::BoxFuture<'a, Result<crate::ExclusionProof, String>> {
            Box::pin(async move {
                Ok(crate::ExclusionProof {
                    request: request.clone(),
                    evidence: "fixture/target-side-isolation".into(),
                })
            })
        }
    }

    struct Refused;
    impl SiteVerifier for Refused {
        fn verify<'a>(
            &'a self,
            _request: &'a ExclusionRequest,
        ) -> kyubi_core::BoxFuture<'a, Result<crate::ExclusionProof, String>> {
            Box::pin(async { Err("site authority unavailable".into()) })
        }
    }

    struct Replayed;
    impl SiteVerifier for Replayed {
        fn verify<'a>(
            &'a self,
            request: &'a ExclusionRequest,
        ) -> kyubi_core::BoxFuture<'a, Result<crate::ExclusionProof, String>> {
            Box::pin(async move {
                let mut proof = Confirmed.verify(request).await?;
                proof.request.next_owner = "another-box".into();
                Ok(proof)
            })
        }
    }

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
            take_over(
                &config,
                &copy,
                &fence_file,
                " ",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .is_err()
        );
        assert!(!fence_file.exists());
        assert_eq!(
            take_over(
                &config,
                &copy,
                &fence_file,
                "night shift",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .unwrap(),
            4
        );
        assert_eq!(own_fence(&fence_file).unwrap(), 4);
        // Sealed in this box's own health log: the takeover said, and its first lease.
        let own = super::super::host::dir(&config).join("health");
        let sealed = held(&own, page, &owners()).await.unwrap();
        assert_eq!((sealed.fence, sealed.holder.as_deref()), (4, Some("box-b")));
        let reader = copy_reader(&own, &owners()).unwrap();
        let rows = reader.rows_since(None, page).await.unwrap();
        let event = rows[0].record().open::<HealthEvent>().unwrap().unwrap();
        assert!(
            event
                .said
                .contains("exclusion evidence: fixture/target-side-isolation")
        );
        // Interrupted publication after sealing: an older counter cannot replay generation 4.
        std::fs::write(&fence_file, "3").unwrap();
        // A second hand-over goes above this box's own number too, never back.
        assert_eq!(
            take_over(
                &config,
                &copy,
                &fence_file,
                "night shift",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .unwrap(),
            5
        );
        // A fence file that does not hold a number is never guessed over.
        std::fs::write(&fence_file, "five").unwrap();
        assert!(
            take_over(
                &config,
                &copy,
                &fence_file,
                "night shift",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn no_verifier_refuses_on_independent_disks_and_after_restarts() {
        let root = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            let dir = root.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let config = config(&dir, name);
            let fence = dir.join("fence");
            std::fs::write(&fence, "7").unwrap();
            // A disconnected replica cannot be consulted as a substitute for exclusion.
            let absent_copy = dir.join("partitioned-copy");
            for _restart in 0..3 {
                let error = take_over(&config, &absent_copy, &fence, "operator", &owners(), None)
                    .await
                    .unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains("configure a site exclusion verifier")
                );
                assert_eq!(std::fs::read_to_string(&fence).unwrap(), "7");
                assert!(!super::super::host::dir(&config).join("health").exists());
                assert!(!dir.join("fence.lock").exists());
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unavailable_mismatched_and_exhausted_authority_never_publish_ownership() {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("copy");
        primary_copy(&copy, &[3]).await;
        let config = config(root.path(), "box-b");
        let fence = root.path().join("fence");
        for verifier in [&Refused as &dyn SiteVerifier, &Replayed] {
            assert!(
                take_over(
                    &config,
                    &copy,
                    &fence,
                    "operator",
                    &owners(),
                    Some(verifier)
                )
                .await
                .is_err()
            );
            assert!(!fence.exists());
            assert!(!super::super::host::dir(&config).join("health").exists());
        }
        std::fs::write(&fence, u64::MAX.to_string()).unwrap();
        assert!(
            take_over(
                &config,
                &copy,
                &fence,
                "operator",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("exhausted")
        );
        assert_eq!(own_fence(&fence).unwrap(), u64::MAX);
        assert!(!super::super::host::dir(&config).join("health").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_pending_verification_excludes_local_competitors_and_cancellation_releases_it() {
        struct Pending(tokio::sync::Notify);
        impl SiteVerifier for Pending {
            fn verify<'a>(
                &'a self,
                _request: &'a ExclusionRequest,
            ) -> kyubi_core::BoxFuture<'a, Result<crate::ExclusionProof, String>> {
                Box::pin(async {
                    self.0.notify_one();
                    std::future::pending().await
                })
            }
        }
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("copy");
        primary_copy(&copy, &[3]).await;
        let config = config(root.path(), "box-b");
        let fence = root.path().join("fence");
        let verifier = Arc::new(Pending(tokio::sync::Notify::new()));
        let attempt = tokio::spawn({
            let (config, copy, fence, verifier) = (
                config.clone(),
                copy.clone(),
                fence.clone(),
                verifier.clone(),
            );
            async move {
                take_over(
                    &config,
                    &copy,
                    &fence,
                    "operator",
                    &owners(),
                    Some(verifier.as_ref()),
                )
                .await
            }
        });
        tokio::time::timeout(std::time::Duration::from_secs(10), verifier.0.notified())
            .await
            .unwrap();
        assert!(
            take_over(&config, &copy, &fence, "other", &owners(), Some(&Confirmed))
                .await
                .is_err()
        );
        assert!(!fence.exists());
        attempt.abort();
        assert!(attempt.await.unwrap_err().is_cancelled());
        assert!(!super::super::host::dir(&config).join("health").exists());
        assert_eq!(
            take_over(
                &config,
                &copy,
                &fence,
                "operator",
                &owners(),
                Some(&Confirmed)
            )
            .await
            .unwrap(),
            4
        );
    }
}
