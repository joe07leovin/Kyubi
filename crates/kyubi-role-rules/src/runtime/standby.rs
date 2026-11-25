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

/// The `[lease]` of a write gateway's configuration.
fn lease_of(gateway: &Path) -> anyhow::Result<kyubi_lease::keeper::LeaseSettings> {
    let text = std::fs::read_to_string(gateway)
        .map_err(|e| anyhow::anyhow!("{}: {e}", gateway.display()))?;
    let table: toml::Table = toml::from_str(&text)?;
    let lease = table.get("lease").cloned().ok_or_else(|| {
        anyhow::anyhow!(
            "{} has no [lease]: this site has no witness",
            gateway.display()
        )
    })?;
    Ok(lease.try_into()?)
}

fn witness_of(
    lease: &kyubi_lease::keeper::LeaseSettings,
    credentials: &dyn kyubi_credentials::CredentialProvider,
) -> anyhow::Result<std::sync::Arc<dyn kyubi_lease_contract::Witness>> {
    let limit = std::num::NonZeroUsize::new(64 * 1024).unwrap_or(std::num::NonZeroUsize::MIN);
    let resolve = |reference: &str| -> Result<String, String> {
        credentials.validate(reference).map_err(|e| e.to_string())?;
        credentials
            .resolve(reference, limit)
            .map(|v| v.expose().to_owned())
            .map_err(|e| e.to_string())
    };
    lease.witness(&resolve).map_err(anyhow::Error::msg)
}

/// Which box holds the site, as the witness holds the lease (audit N02).
pub(crate) fn witness_status(
    gateway: &Path,
    credentials: &dyn kyubi_credentials::CredentialProvider,
) -> anyhow::Result<()> {
    let lease = lease_of(gateway)?;
    let witness = witness_of(&lease, credentials)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match runtime.block_on(witness.read()) {
        Ok(Some(held)) if held.holder.is_empty() => println!(
            "No box holds the site (the lease was given up at fencing number {}).",
            held.generation
        ),
        Ok(Some(held)) => println!(
            "{} holds the site with fencing number {}{}.",
            held.holder,
            held.generation,
            if held.holder == lease.me {
                " (this box)"
            } else {
                ""
            }
        ),
        Ok(None) => println!("No box ever held the site at this witness."),
        Err(e) => println!("{e}; no box can take over until the witness answers."),
    }
    if lease.take_file.exists() {
        println!(
            "This box was asked to take over: its write gateway takes the lease once the witness gives it."
        );
    }
    Ok(())
}

/// The hand-over through the witness: who hands over is sealed in this box's health log, then
/// this box's write gateway is asked to take the lease. The witness gives it only once the old
/// holder's lease ran out by its rules; until then nothing changes (audit N02).
pub(crate) fn take_over_at_witness(
    config: &Path,
    gateway: &Path,
    by: &str,
    owners: &kyubi_core::KindOwners,
    credentials: &dyn kyubi_credentials::CredentialProvider,
) -> anyhow::Result<()> {
    anyhow::ensure!(!by.trim().is_empty(), "say who hands over (--by)");
    let lease = lease_of(gateway)?;
    // The witness must answer now: a hand-over to a witness that cannot be reached is refused.
    let witness = witness_of(&lease, credentials)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let held = runtime
        .block_on(witness.read())
        .map_err(|e| anyhow::anyhow!("{e}: no hand-over without the witness"))?;
    let (holder, generation) = held.map_or((String::new(), 0), |l| (l.holder, l.generation));
    let channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?;
    let dir = super::host::dir(config).join("health");
    std::fs::create_dir_all(&dir)?;
    let wal = kyubi_collector::at_rest::chosen(WalConfig::builder(
        &dir,
        LogId {
            edge,
            kind: LogKind::Derived,
        },
        LogMode::Sealing,
        Arc::new(log_view::NoAlarms),
    ))
    .owners(owners.clone())
    .build()?;
    let at_ms = log_view::now().get();
    runtime.block_on(async {
        let mut writer = WalWriter::<Sealing>::open(wal).await?;
        writer
            .append(vec![Record::of(&HealthEvent {
                watch: "standby".into(),
                said: format!(
                    "asked to take the site over at the witness from {} (fencing number {generation}), handed over by {by}",
                    if holder.is_empty() { "no holder" } else { &holder }
                ),
                measured: None,
                at_ms,
            })?])
            .await?;
        writer.record_acked_head().await?;
        writer.close().await?;
        anyhow::Ok(())
    })?;
    if let Some(parent) = lease.take_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    kyubi_fs::save(&lease.take_file, format!("by {by} at {at_ms}\n").as_bytes())?;
    println!(
        "Asked this box's write gateway to take the site over. The witness gives it the lease once {}'s has run out; `kyubi standby status --gateway` shows when.",
        if holder.is_empty() {
            "the old holder"
        } else {
            &holder
        }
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

    struct Token;
    impl kyubi_credentials::CredentialProvider for Token {
        fn resolve(
            &self,
            reference: &str,
            limit: std::num::NonZeroUsize,
        ) -> Result<kyubi_credentials::SecretValue, kyubi_credentials::CredentialError> {
            assert_eq!(reference, "env:EXAMPLE_TOKEN");
            kyubi_credentials::SecretValue::new(kyubi_lease::testing::TOKEN.to_owned(), limit)
        }
    }

    #[test]
    fn a_hand_over_goes_through_the_witness_and_is_refused_without_it() {
        // Audit N02: the person's hand-over is sealed, then this box's gateway is asked to take
        // the lease; with the witness unreachable nothing is asked.
        let far = tokio::runtime::Runtime::new().unwrap();
        let api = far.block_on(kyubi_lease::testing::FakeApi::start());
        let dir = tempfile::tempdir().unwrap();
        let config = config(dir.path(), "box-b");
        let gateway = dir.path().join("gateway.toml");
        let take = dir.path().join("lease-take");
        std::fs::write(
            &gateway,
            format!(
                "edge = 'box-b'\n[lease]\nme = 'box-b'\nboxes = ['box-a.example', 'box-b.example']\nttl_ms = 3000\nmargin_ms = 800\ndrift_ms = 300\ntake_file = {take:?}\n[lease.kubernetes]\nserver = '{}'\nnamespace = 'example-site'\nname = 'example-writer'\ntoken = 'env:EXAMPLE_TOKEN'\ncall_ms = 1000\nanswer_bytes = 65536\nplaintext_fixture = true\n",
                api.url
            ),
        )
        .unwrap();
        // No one ever held the site: the hand-over is still sealed and asked.
        take_over_at_witness(&config, &gateway, "example-engineer", &owners(), &Token).unwrap();
        assert!(
            std::fs::read_to_string(&take)
                .unwrap()
                .starts_with("by example-engineer")
        );
        witness_status(&gateway, &Token).unwrap();
        // Without a person: refused before anything.
        assert!(take_over_at_witness(&config, &gateway, " ", &owners(), &Token).is_err());
        // The witness down: refused, and no new request is left.
        std::fs::remove_file(&take).unwrap();
        api.set(kyubi_lease::testing::Mode::Cut);
        let refused =
            take_over_at_witness(&config, &gateway, "example-engineer", &owners(), &Token)
                .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("no hand-over without the witness"),
            "{refused}"
        );
        assert!(!take.exists());
        drop(api);
        drop(far);
    }
}
