//! The other box's write log, as a copy the link keeps current (hole 31, write-ownership.md 2
//! and 10): read with every trust record checked again against its own signatures, under the
//! policy then in force in that log, and carried into this box's log: its holds (a hold
//! survives a take-over) and the highest generation it wrote under (a generation is never
//! reused). Nothing is trusted from the copy that its own records do not prove.
use crate::trust::{self, Trust};
use anyhow::{Result, anyhow, ensure};
use kyubi_command::{CommandCoordinator, CoordinatorError};
use kyubi_core::{Limit, LogKind, LogStore};
use kyubi_security::approval::ownership::kyubi_writes;
use kyubi_security::approval::trust::{TrustEvent, TrustRecord, TrustState};
use kyubi_wal::{Manifest, WalConfig, WalReader};
use std::path::Path;
use std::sync::Arc;

/// The trust the copy's own records prove, every record checked again as it is read; one that
/// does not hold is set aside, as on the box that sealed it.
///
/// # Errors
/// The copy cannot be read, is not a write log, or its chain is broken.
pub(crate) fn read(
    dir: &Path,
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
    page: std::num::NonZeroU32,
) -> Result<TrustState> {
    let manifest = Manifest::decode(&std::fs::read(dir.join("MANIFEST"))?)?;
    ensure!(
        manifest.log.kind == LogKind::Write,
        "the other box's copy at {} is not a write log",
        dir.display()
    );
    let log = manifest.log.clone();
    let cfg = WalConfig::builder(dir, manifest.log, manifest.mode, Arc::new(crate::Alarms))
        .plaintext("the gateway process holds no site cipher")
        .policy(storage)
        .owners(owners.clone())
        .build()?;
    // Read-only, nothing repaired: the copy is served up to the head its own ACKED names.
    let reader = WalReader::open_detached(cfg)?;
    let mut state = TrustState::default();
    let mut cursor = None;
    let mut head = None;
    loop {
        let rows = reader.rows_since_blocking(cursor, Limit::new(page.get())?)?;
        let Some(last) = rows.last() else { break };
        cursor = Some(last.id());
        // The copy's chain verifies, page by page, or nothing of it is believed.
        head = Some(match head {
            None => kyubi_core::verify(&log, rows.iter().cloned())
                .map_err(|e| anyhow!("the other box's copy: {e:?}"))?
                .ok_or_else(|| anyhow!("the other box's copy is empty"))?,
            Some(head) => kyubi_core::verify_from(head, rows.iter().cloned())
                .map_err(|e| anyhow!("the other box's copy: {e:?}"))?,
        });
        for row in &rows {
            let Some(opened) = row.open::<TrustRecord>() else {
                continue;
            };
            let position = row.id().get();
            match opened {
                Ok(record) => {
                    if let Err(reason) = state.apply(&record.0, position) {
                        state.quarantine(position, Some(&record.0), &reason);
                    }
                }
                Err(_) => state.quarantine(position, None, "unreadable"),
            }
        }
    }
    Ok(state)
}

/// What to seal here from the other box's proven trust: its highest generation, when above
/// this log's, and each of its holds this log neither holds nor carried before (and only on a
/// point Kyubi writes under the policy in force here). Conservative: a hold here is never
/// dropped because the copy released it.
pub(crate) fn carried(own: &TrustState, peer: &TrustState, at_ms: i64) -> Vec<TrustEvent> {
    let mut events = Vec::new();
    let highest = peer.ownership().highest_tenure();
    if highest > own.ownership().highest_tenure() {
        events.push(TrustEvent::Tenure {
            generation: highest,
            holder: "the other box".into(),
            at_ms,
        });
    }
    let Some(policy) = own.policy() else {
        return events;
    };
    for hold in peer.ownership().holds() {
        if own.ownership().hold(&hold.target).is_some()
            || own.ownership().last_copied(&hold.target) == Some(&hold.digest)
            || !kyubi_writes(policy, &hold.target)
        {
            continue;
        }
        events.push(TrustEvent::Held {
            target: hold.target.clone(),
            kyubi: hold.kyubi,
            other: hold.other,
            seen_at_ms: hold.seen_at_ms,
            source: hold.source.clone(),
            copied: Some(kyubi_fs::hex::encode(&hold.digest)),
            at_ms,
        });
    }
    events
}

/// Read the copy and seal what it carries over, each record checked as it is sealed.
///
/// # Errors
/// The copy cannot be read, or the write log failed.
pub(crate) async fn carry_over<L: LogStore>(
    coordinator: &mut CommandCoordinator<L>,
    trust: &Trust,
    dir: &Path,
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
    page: std::num::NonZeroU32,
) -> Result<()> {
    let peer = read(dir, storage, owners, page)?;
    let events = carried(&trust::lock(trust), &peer, crate::now().get());
    for event in events {
        match coordinator.seal(trust::record(event)?).await {
            Ok(()) => {}
            Err(CoordinatorError::Refused(reason)) => {
                eprintln!("from the other box's write log, not carried over: {reason}");
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    //! A hold survives a take-over: the standby replays the other box's sealed records, each
    //! checked again, and carries the hold and the highest generation into its own log.
    use super::*;
    use crate::trust::tests as t;
    use kyubi_core::{EdgeId, LogId};
    use kyubi_security::approval::testing::{SoftKey, sign_policy};
    use kyubi_wal::{LogMode, Sealing, WalWriter};

    fn policy_event(state: &TrustState, root: &SoftKey, key: &SoftKey) -> TrustEvent {
        t::policy_event(state, sign_policy(t::first(root, key), &[root]))
    }

    fn held(other: i64) -> TrustEvent {
        TrustEvent::Held {
            target: "speed".into(),
            kyubi: Some(40),
            other,
            seen_at_ms: 9,
            source: "source log record 12".into(),
            copied: None,
            at_ms: 10,
        }
    }

    #[tokio::test]
    async fn the_standby_carries_the_other_boxs_hold_and_generation_once() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        // The primary's write log, as the link copied it.
        let dir = tempfile::tempdir().unwrap();
        let log = LogId::write(EdgeId::new("box-a").unwrap());
        let cfg = WalConfig::builder(dir.path(), log, LogMode::Sealing, Arc::new(crate::Alarms))
            .plaintext("test fixture")
            .build()
            .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        let mut primary = TrustState::default();
        let events = [
            policy_event(&primary, &root, &key),
            TrustEvent::Tenure {
                generation: 7,
                holder: "box-a".into(),
                at_ms: 1,
            },
            held(77),
        ];
        for (position, event) in events.iter().enumerate() {
            primary.apply(event, position as u64 + 1).unwrap();
            writer
                .append(vec![trust::record(event.clone()).unwrap()])
                .await
                .unwrap();
        }
        writer.close().await.unwrap();
        let copy = read(
            dir.path(),
            Default::default(),
            &Default::default(),
            std::num::NonZeroU32::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(copy.ownership().highest_tenure(), 7);
        assert!(copy.ownership().hold("speed").is_some());
        // The standby, with its own log and the same policy.
        let mut standby = TrustState::default();
        standby
            .apply(&policy_event(&standby, &root, &key), 1)
            .unwrap();
        let carried = carried(&standby, &copy, 20);
        assert_eq!(carried.len(), 2, "{carried:?}");
        for (position, event) in carried.iter().enumerate() {
            standby.apply(event, position as u64 + 2).unwrap();
        }
        assert_eq!(standby.ownership().highest_tenure(), 7);
        let hold = standby.ownership().hold("speed").unwrap();
        assert_eq!((hold.kyubi, hold.other), (Some(40), 77));
        // Read again at the next tenure: nothing new, and a hold released here stays released.
        assert!(super::carried(&standby, &copy, 21).is_empty());
        let digest = standby.policy_digest().unwrap();
        let release = TrustEvent::ReleaseSigned {
            target: "speed".into(),
            hold: kyubi_fs::hex::encode(&hold.digest),
            signature: key.sign(
                &kyubi_security::approval::testing::site(),
                kyubi_security::approval::digest::Purpose::Release,
                &kyubi_security::approval::digest::release(&hold.digest, &digest),
            ),
            person: "operator-b".into(),
            at_ms: 22,
        };
        standby.apply(&release, 4).unwrap();
        assert!(standby.ownership().hold("speed").is_none());
        assert!(super::carried(&standby, &copy, 23).is_empty());
    }

    #[test]
    fn a_doctored_copy_is_not_believed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            read(
                dir.path(),
                Default::default(),
                &Default::default(),
                std::num::NonZeroU32::MIN
            )
            .is_err(),
            "no copy: an error, never an empty trust"
        );
    }
}
