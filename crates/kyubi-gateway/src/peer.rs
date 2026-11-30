//! The other box's write log, as a copy the standby import keeps current (`kyubi replica
//! import`, run by the link; hole 31, write-ownership.md 2 and 10): read with every trust record
//! checked again against its own signatures, under the policy then in force in that log, and
//! carried into this box's log: its holds (a hold survives a take-over), its commissioning
//! results and the highest generation it wrote under (a generation is never reused). Nothing is
//! trusted from the copy that its own records do not prove. The copy holds what the other box had
//! acknowledged (`ACKED`) when it was last imported: a record sealed there since reaches this box
//! at the next import, and is carried at the next start or tenure.
use crate::trust::{self, Trust};
use anyhow::{Result, anyhow, ensure};
use kyubi_command::{CommandCoordinator, CoordinatorError};
use kyubi_core::{EdgeId, Limit, LogId, LogKind, LogStore};
use kyubi_security::approval::ownership::{CommissionResult, kyubi_writes};
use kyubi_security::approval::trust::{TrustEvent, TrustRecord, TrustState};
use kyubi_wal::{Manifest, WalConfig, WalReader};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

/// What the copy must match to be believed at all (hole 31): it is the paired box's write log,
/// its first policy was trusted with the root this box pinned, the policy in force there is the
/// one in force here, and no generation in it is above what the witness confirmed to this box.
pub(crate) struct Expected {
    /// The paired box's write log, as configured (never the copy's own word for it).
    pub(crate) log: LogId,
    /// The admin fingerprints this box's first policy was trusted with (its pinned root).
    pub(crate) root: Vec<String>,
    /// The digest of the policy in force here.
    pub(crate) policy: [u8; 32],
    /// The highest generation the witness confirmed to this box (0: none yet, so no tenure in
    /// the copy is believed).
    pub(crate) tenure_bound: u64,
}

/// The copy, believed or refused.
pub(crate) enum Seen {
    /// What its own records prove.
    Believed(Box<TrustState>),
    /// Why nothing of it is believed.
    Refused(String),
}

/// Why a record the copy's own chain holds still proves nothing here, when it does not: a tenure
/// sealed under no policy or above the witness's bound (a tenure carries no signature, so only
/// the witness can vouch for its number), and a commissioning result without its signed and
/// started commissioning in the same log (one carried into the copy proves nothing here).
fn unproven(
    state: &TrustState,
    event: &TrustEvent,
    tenure_bound: u64,
    started: &BTreeSet<String>,
) -> Option<&'static str> {
    match event {
        TrustEvent::Tenure { .. } if state.policy_digest().is_none() => {
            Some("a tenure sealed under no policy")
        }
        TrustEvent::Tenure { generation, .. } if *generation > tenure_bound => {
            Some("a generation above the one the witness confirmed to this box")
        }
        TrustEvent::Commissioned {
            copied: Some(_), ..
        } => Some("a commissioning carried into the copy, without its proof there"),
        TrustEvent::Commissioned { target, result, .. }
            if *result != CommissionResult::NotDone && !started.contains(target) =>
        {
            Some("a commissioning result without its signed and started commissioning")
        }
        _ => None,
    }
}

/// The started commissionings, after a record of the copy held.
fn proof(started: &mut BTreeSet<String>, event: &TrustEvent) {
    match event {
        TrustEvent::CommissionSigned { target, .. } | TrustEvent::Commissioned { target, .. } => {
            started.remove(target);
        }
        TrustEvent::CommissionStarted { target, .. } => {
            started.insert(target.clone());
        }
        _ => {}
    }
}

/// The trust the copy's own records prove, every record checked again as it is read; one that
/// does not hold, or proves nothing here ([`unproven`]), is set aside. The copy as a whole is
/// refused when it is not the paired box's write log, or its policy chain does not start at this
/// box's pinned root and end at the policy in force here.
///
/// # Errors
/// The copy cannot be read, is not a write log, or its chain is broken.
pub(crate) fn read(
    dir: &Path,
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
    page: std::num::NonZeroU32,
    signed_limit: std::num::NonZeroUsize,
    expected: &Expected,
) -> Result<Seen> {
    let manifest = Manifest::decode(&std::fs::read(dir.join("MANIFEST"))?)?;
    ensure!(
        manifest.log.kind == LogKind::Write,
        "the other box's copy at {} is not a write log",
        dir.display()
    );
    if manifest.log != expected.log {
        return Ok(Seen::Refused(format!(
            "it is the log {}, not the paired box's write log {}",
            manifest.log, expected.log
        )));
    }
    let log = manifest.log.clone();
    let cfg = WalConfig::builder(dir, manifest.log, manifest.mode, Arc::new(crate::Alarms))
        .plaintext("the gateway process holds no site cipher")
        .policy(storage)
        .owners(owners.clone())
        .build()?;
    // Read-only, nothing repaired: the copy is served up to the head its own ACKED names (the
    // standby import's replica, or a plain copy).
    let reader = WalReader::open_detached(cfg)?;
    let mut state = TrustState::new(signed_limit);
    let mut started = BTreeSet::new();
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
                    let event = &record.0;
                    if let Some(reason) = unproven(&state, event, expected.tenure_bound, &started) {
                        state.quarantine(position, Some(event), reason);
                        continue;
                    }
                    match state.apply(event, position) {
                        Ok(()) => proof(&mut started, event),
                        Err(reason) => state.quarantine(position, Some(event), &reason),
                    }
                }
                Err(_) => state.quarantine(position, None, "unreadable"),
            }
        }
    }
    if let Some(broken) = state.broken() {
        return Ok(Seen::Refused(format!(
            "its policy chain does not hold ({broken})"
        )));
    }
    if state.root_fingerprints() != expected.root.as_slice() {
        return Ok(Seen::Refused(
            "its first policy was trusted with other admin keys than the root this box pinned"
                .into(),
        ));
    }
    if state.policy_digest() != Some(expected.policy) {
        return Ok(Seen::Refused(
            "the policy in force there is not the one in force here".into(),
        ));
    }
    Ok(Seen::Believed(Box::new(state)))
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
    // A commissioning proves the controller, not the box: the other box's carries over (once,
    // and only when newer than this box's own).
    for (target, done) in peer.ownership().commissions() {
        if own.ownership().last_copied_commission(target) == Some(&done.digest)
            || own
                .ownership()
                .commission(target)
                .is_some_and(|c| c.at_ms >= done.at_ms)
            || !kyubi_writes(policy, target)
        {
            continue;
        }
        events.push(TrustEvent::Commissioned {
            target: target.clone(),
            result: done.result,
            words: done.words.clone(),
            copied: Some(kyubi_fs::hex::encode(&done.digest)),
            at_ms,
        });
    }
    events
}

/// Read the copy and seal what it carries over, each record checked as it is sealed; a tenure in
/// it counts only up to `tenure_bound`, the highest generation the witness confirmed to this box.
/// A copy that is refused ([`read`]) carries nothing, and this box goes on as it was.
///
/// # Errors
/// The copy cannot be read, or the write log failed.
pub(crate) async fn carry_over<L: LogStore>(
    coordinator: &mut CommandCoordinator<L>,
    trust: &Trust,
    peer: &crate::config::PeerWriteLog,
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &kyubi_core::KindOwners,
    page: std::num::NonZeroU32,
    tenure_bound: u64,
) -> Result<()> {
    let (signed_limit, expected) = {
        let state = trust::lock(trust);
        let Some(policy) = state.policy_digest() else {
            eprintln!(
                "the other box's write log copy is not read: no approval policy is sealed here"
            );
            return Ok(());
        };
        (
            state.signed_limit(),
            Expected {
                log: LogId::write(EdgeId::new(&peer.edge)?),
                root: state.root_fingerprints().to_vec(),
                policy,
                tenure_bound,
            },
        )
    };
    let seen = match read(&peer.path, storage, owners, page, signed_limit, &expected)? {
        Seen::Believed(seen) => seen,
        Seen::Refused(reason) => {
            eprintln!(
                "the other box's write log copy at {} is refused, nothing of it is carried over: {reason}",
                peer.path.display()
            );
            return Ok(());
        }
    };
    let events = carried(&trust::lock(trust), &seen, crate::now().get());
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

/// What says the copy changed: its manifest and the acknowledged head the import wrote last, a
/// few bytes whatever the copy holds (`None`: unreadable, or no head yet).
fn mark(dir: &Path) -> Option<Vec<u8>> {
    let mut mark = std::fs::read(dir.join(kyubi_wal::names::MANIFEST_FILE)).ok()?;
    mark.extend(std::fs::read(dir.join(kyubi_wal::names::ACKED_FILE)).ok()?);
    Some(mark)
}

/// The copy as last carried over, and the witness's bound it was read with (hole 31
/// follow-up): a tenure held here reads the copy again only when the import changed it or the
/// witness confirmed a higher generation, so a held write costs two small file reads, never a
/// read of the copy's log.
#[derive(Clone, Default)]
pub(crate) struct Watch(Arc<std::sync::Mutex<Option<Read>>>);

/// The copy's mark and the witness's bound one carry-over read it with.
type Read = (Option<Vec<u8>>, u64);

impl Watch {
    /// Whether the copy, or the bound it would be read with, changed since it was last carried
    /// over (or it was never carried over).
    pub(crate) fn changed(&self, dir: &Path, tenure_bound: u64) -> bool {
        let last = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        last.as_ref() != Some(&(mark(dir), tenure_bound))
    }

    /// [`carry_over`], remembering the copy it read: its mark is taken first, so an import
    /// meanwhile is seen as a change the next time.
    ///
    /// # Errors
    /// As [`carry_over`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn carry_over<L: LogStore>(
        &self,
        coordinator: &mut CommandCoordinator<L>,
        trust: &Trust,
        peer: &crate::config::PeerWriteLog,
        storage: kyubi_adapter_contract::configuration::StoragePolicy,
        owners: &kyubi_core::KindOwners,
        page: std::num::NonZeroU32,
        tenure_bound: u64,
    ) -> Result<()> {
        let seen = mark(&peer.path);
        carry_over(
            coordinator,
            trust,
            peer,
            storage,
            owners,
            page,
            tenure_bound,
        )
        .await?;
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((seen, tenure_bound));
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    //! A hold survives a take-over: the standby replays the other box's sealed records, each
    //! checked again, and carries the hold and the highest generation into its own log.
    use super::*;
    use crate::trust::tests as t;
    use kyubi_security::approval::digest::{Purpose, commission};
    use kyubi_security::approval::testing::{SoftKey, sign_policy, site, trust_state};
    use kyubi_wal::{LogMode, Sealing, WalWriter};

    pub(crate) fn policy_event(state: &TrustState, root: &SoftKey, key: &SoftKey) -> TrustEvent {
        t::policy_event(state, sign_policy(t::first(root, key), &[root]))
    }

    /// What this box (`own`) expects of box A's copy, with the witness's bound.
    fn expected(own: &TrustState, tenure_bound: u64) -> Expected {
        Expected {
            log: LogId::write(EdgeId::new("box-a").unwrap()),
            root: own.root_fingerprints().to_vec(),
            policy: own.policy_digest().unwrap(),
            tenure_bound,
        }
    }

    /// This box: its own log with the site's first policy (the same signed version the other
    /// box sealed, `first`).
    fn standby(first: &TrustEvent) -> TrustState {
        let mut standby = trust_state();
        standby.apply(first, 1).unwrap();
        standby
    }

    fn believed(seen: Seen) -> TrustState {
        match seen {
            Seen::Believed(state) => *state,
            Seen::Refused(reason) => panic!("refused: {reason}"),
        }
    }

    fn refused(seen: Seen) -> String {
        match seen {
            Seen::Believed(_) => panic!("a copy that should be refused was believed"),
            Seen::Refused(reason) => reason,
        }
    }

    /// `events` sealed in the write log of `edge` at `dir`, as the link would copy it.
    pub(crate) async fn sealed_log(dir: &Path, edge: &str, events: &[TrustEvent]) {
        let log = LogId::write(EdgeId::new(edge).unwrap());
        let cfg = WalConfig::builder(dir, log, LogMode::Sealing, Arc::new(crate::Alarms))
            .plaintext("test fixture")
            .build()
            .unwrap();
        let mut writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        for event in events {
            writer
                .append(vec![trust::record(event.clone()).unwrap()])
                .await
                .unwrap();
        }
        writer.close().await.unwrap();
    }

    fn read_copy(dir: &Path, expected: &Expected) -> Seen {
        read(
            dir,
            Default::default(),
            &Default::default(),
            std::num::NonZeroU32::new(2).unwrap(),
            std::num::NonZeroUsize::new(64).unwrap(),
            expected,
        )
        .unwrap()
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
        let mut primary = trust_state();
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
        // The standby, with its own log and the same policy; the witness confirmed 7 to it.
        let mut standby = standby(&events[0]);
        let copy = believed(
            read(
                dir.path(),
                Default::default(),
                &Default::default(),
                std::num::NonZeroU32::new(1).unwrap(),
                std::num::NonZeroUsize::new(64).unwrap(),
                &expected(&standby, 7),
            )
            .unwrap(),
        );
        assert_eq!(copy.ownership().highest_tenure(), 7);
        assert!(copy.ownership().hold("speed").is_some());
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

    /// The `kyubi` program of this checkout, built now (the standby import is its
    /// `replica import`).
    fn kyubi_program() -> std::path::PathBuf {
        let mut build = std::process::Command::new(env!("CARGO"));
        build.args([
            "build",
            "--locked",
            "-p",
            "kyubi-bin",
            "--bin",
            "kyubi",
            "--message-format=json",
        ]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        let output = build
            .stderr(std::process::Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "building kyubi failed");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == "kyubi")
            .find_map(|m| m["executable"].as_str().map(std::path::PathBuf::from))
            .unwrap()
    }

    fn import(kyubi: &Path, from: &Path, to: &Path, work: &Path) {
        let out = std::process::Command::new(kyubi)
            .current_dir(work)
            .args(["replica", "import", "--from"])
            .arg(from)
            .arg("--to")
            .arg(to)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "the standby import failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    async fn append(dir: &Path, events: &[TrustEvent]) {
        // Closing records the acknowledged head: what the import copies up to.
        sealed_log(dir, "box-a", events).await;
    }

    fn copy_of(dir: &Path, expected: &Expected) -> TrustState {
        believed(
            read(
                dir,
                Default::default(),
                &Arc::new(kyubi_security::approval::trust::owners()),
                std::num::NonZeroU32::new(2).unwrap(),
                std::num::NonZeroUsize::new(64).unwrap(),
                expected,
            )
            .unwrap(),
        )
    }

    /// Hole 31, item 4: the copy the standby reads is the one the standby import (`kyubi replica
    /// import`, the program the link runs) writes, and each import brings what the other box
    /// sealed since: a later hold, a commissioning and a newer generation reach the standby.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_standby_import_keeps_the_other_boxs_holds_and_commissioning_current() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let work = tempfile::tempdir().unwrap();
        let (primary, copy) = (work.path().join("box-a-write"), work.path().join("copy"));
        let kyubi = kyubi_program();
        let first = policy_event(&trust_state(), &root, &key);
        let mut standby = standby(&first);
        let mut a = trust_state();
        a.apply(&first, 1).unwrap();
        append(
            &primary,
            &[
                first,
                TrustEvent::Tenure {
                    generation: 7,
                    holder: "box-a".into(),
                    at_ms: 1,
                },
            ],
        )
        .await;
        import(&kyubi, &primary, &copy, work.path());
        let seen = copy_of(&copy, &expected(&standby, 8));
        assert_eq!(seen.ownership().highest_tenure(), 7);
        assert!(seen.ownership().hold("speed").is_none());
        // Box A seals a hold, a commissioning and a new generation after the first import.
        let policy = a.policy_digest().unwrap();
        append(
            &primary,
            &[
                held(77),
                TrustEvent::CommissionSigned {
                    target: "speed".into(),
                    signature: key.sign(
                        &site(),
                        Purpose::Commission,
                        &commission("speed", 0, &policy),
                    ),
                    person: "operator-b".into(),
                    at_ms: 12,
                },
                TrustEvent::CommissionStarted {
                    target: "speed".into(),
                    at_ms: 13,
                },
                TrustEvent::Commissioned {
                    target: "speed".into(),
                    result: CommissionResult::Proven,
                    words: "the controller refused a deliberately stale write (6/max): proven"
                        .into(),
                    copied: None,
                    at_ms: 14,
                },
                TrustEvent::Tenure {
                    generation: 8,
                    holder: "box-a".into(),
                    at_ms: 15,
                },
            ],
        )
        .await;
        // Not in the copy until the next import.
        assert!(
            copy_of(&copy, &expected(&standby, 8))
                .ownership()
                .hold("speed")
                .is_none()
        );
        import(&kyubi, &primary, &copy, work.path());
        let seen = copy_of(&copy, &expected(&standby, 8));
        assert_eq!(seen.quarantined().0, 0, "{:?}", seen.quarantined());
        assert_eq!(seen.ownership().highest_tenure(), 8);
        assert_eq!(seen.ownership().hold("speed").map(|h| h.other), Some(77));
        assert_eq!(
            seen.ownership().commission("speed").map(|c| c.result),
            Some(CommissionResult::Proven)
        );
        // The standby carries all three into its own log, once.
        let events = carried(&standby, &seen, 30);
        assert_eq!(events.len(), 3, "{events:?}");
        for (n, event) in events.iter().enumerate() {
            standby.apply(event, n as u64 + 2).unwrap();
        }
        assert_eq!(standby.ownership().highest_tenure(), 8);
        assert!(standby.ownership().hold("speed").is_some());
        assert_eq!(
            standby.ownership().commission("speed").map(|c| c.result),
            Some(CommissionResult::Proven)
        );
        assert!(carried(&standby, &seen, 31).is_empty(), "once each");
    }

    #[test]
    fn a_doctored_copy_is_not_believed() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let dir = tempfile::tempdir().unwrap();
        assert!(
            read(
                dir.path(),
                Default::default(),
                &Default::default(),
                std::num::NonZeroU32::MIN,
                std::num::NonZeroUsize::MIN,
                &expected(&standby(&policy_event(&trust_state(), &root, &key)), 0),
            )
            .is_err(),
            "no copy: an error, never an empty trust"
        );
    }

    /// Hole 31 review, items 1 and 2: a tenure carries no signature, so a forged one in the copy
    /// is believed only up to what the witness confirmed to this box; a copy that names the
    /// highest generation there is cannot stop the site, which seals its own next one.
    #[tokio::test]
    async fn a_forged_generation_in_the_copy_is_refused_and_the_site_keeps_writing() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let first = policy_event(&trust_state(), &root, &key);
        let mut standby = standby(&first);
        let dir = tempfile::tempdir().unwrap();
        sealed_log(
            dir.path(),
            "box-a",
            &[
                // Before any policy: proves nothing.
                TrustEvent::Tenure {
                    generation: 5,
                    holder: "box-a".into(),
                    at_ms: 1,
                },
                first,
                TrustEvent::Tenure {
                    generation: 7,
                    holder: "box-a".into(),
                    at_ms: 2,
                },
                TrustEvent::Tenure {
                    generation: u64::MAX,
                    holder: "box-a".into(),
                    at_ms: 3,
                },
                held(77),
            ],
        )
        .await;
        // The witness confirmed generation 8 to this box: 7 is believed, u64::MAX is not.
        let copy = believed(read_copy(dir.path(), &expected(&standby, 8)));
        assert_eq!(copy.ownership().highest_tenure(), 7);
        assert_eq!(copy.quarantined().0, 2, "{:?}", copy.quarantined());
        assert!(
            copy.ownership().hold("speed").is_some(),
            "the hold still counts"
        );
        let events = carried(&standby, &copy, 20);
        assert!(
            events.iter().all(|e| !matches!(
                e,
                TrustEvent::Tenure { generation, .. } if *generation > 7
            )),
            "{events:?}"
        );
        for (n, event) in events.iter().enumerate() {
            standby.apply(event, n as u64 + 2).unwrap();
        }
        // This box seals its own tenure and writes under it.
        standby
            .apply(
                &TrustEvent::Tenure {
                    generation: 8,
                    holder: "box-b".into(),
                    at_ms: 30,
                },
                10,
            )
            .unwrap();
        assert_eq!(standby.ownership().highest_tenure(), 8);
        // At start no witness has confirmed anything: no tenure of the copy is believed.
        let copy = believed(read_copy(dir.path(), &expected(&standby, 0)));
        assert_eq!(copy.ownership().highest_tenure(), 0);
    }

    /// A commissioning result counts only with its signed and started commissioning in the same
    /// log: one written into the copy without them, or one the copy says it carried, is refused.
    #[tokio::test]
    async fn a_forged_commissioning_in_the_copy_is_refused() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let first = policy_event(&trust_state(), &root, &key);
        let standby = standby(&first);
        let proven = |copied: Option<String>| TrustEvent::Commissioned {
            target: "speed".into(),
            result: CommissionResult::Proven,
            words: "the controller refused a deliberately stale write (6/max): proven".into(),
            copied,
            at_ms: 14,
        };
        let policy = standby.policy_digest().unwrap();
        let signed = TrustEvent::CommissionSigned {
            target: "speed".into(),
            signature: key.sign(
                &site(),
                Purpose::Commission,
                &commission("speed", 0, &policy),
            ),
            person: "operator-b".into(),
            at_ms: 12,
        };
        for (events, why) in [
            (vec![first.clone(), proven(None)], "no signed commissioning"),
            (
                vec![first.clone(), proven(Some(kyubi_fs::hex::encode(&[7; 32])))],
                "said to be carried",
            ),
            (
                vec![first.clone(), signed.clone(), proven(None)],
                "signed but never started",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            sealed_log(dir.path(), "box-a", &events).await;
            let copy = believed(read_copy(dir.path(), &expected(&standby, 8)));
            assert!(copy.ownership().commission("speed").is_none(), "{why}");
            assert!(carried(&standby, &copy, 20).is_empty(), "{why}");
        }
        // With its signed and started commissioning: carried.
        let dir = tempfile::tempdir().unwrap();
        let started = TrustEvent::CommissionStarted {
            target: "speed".into(),
            at_ms: 13,
        };
        sealed_log(dir.path(), "box-a", &[first, signed, started, proven(None)]).await;
        let copy = believed(read_copy(dir.path(), &expected(&standby, 8)));
        assert_eq!(
            copy.ownership().commission("speed").map(|c| c.result),
            Some(CommissionResult::Proven)
        );
        assert_eq!(carried(&standby, &copy, 20).len(), 1);
    }

    /// The copy as a whole is refused when it is not the paired box's write log, when its first
    /// policy was trusted with another root than this box pinned, or when the policy in force
    /// there is not the one here.
    #[tokio::test]
    async fn a_copy_of_another_log_root_or_policy_is_refused() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let first = policy_event(&trust_state(), &root, &key);
        let standby = standby(&first);
        let tenure = TrustEvent::Tenure {
            generation: 7,
            holder: "box-a".into(),
            at_ms: 2,
        };
        // Another box's log.
        let dir = tempfile::tempdir().unwrap();
        sealed_log(dir.path(), "box-c", &[first.clone(), tenure.clone()]).await;
        let reason = refused(read_copy(dir.path(), &expected(&standby, 8)));
        assert!(reason.contains("box-c"), "{reason}");
        // Another root, trusted on first use in the copy.
        let other = SoftKey::es256("other-root");
        let dir = tempfile::tempdir().unwrap();
        sealed_log(
            dir.path(),
            "box-a",
            &[policy_event(&trust_state(), &other, &key), tenure.clone()],
        )
        .await;
        let reason = refused(read_copy(dir.path(), &expected(&standby, 8)));
        assert!(reason.contains("root"), "{reason}");
        // The same root, but a policy that is not the one in force here.
        let mut changed = standby.policy().unwrap().clone();
        changed.unsigned_requesters.clear();
        let dir = tempfile::tempdir().unwrap();
        sealed_log(
            dir.path(),
            "box-a",
            &[
                t::policy_event(&trust_state(), sign_policy(changed, &[&root])),
                tenure.clone(),
            ],
        )
        .await;
        let reason = refused(read_copy(dir.path(), &expected(&standby, 8)));
        assert!(reason.contains("policy in force"), "{reason}");
        // A policy record that does not hold breaks the chain.
        let dir = tempfile::tempdir().unwrap();
        let mut forged = first;
        if let TrustEvent::Policy { signed, .. } = &mut forged {
            signed.policy.kill_clear_approvals = 2;
        }
        sealed_log(dir.path(), "box-a", &[forged, tenure]).await;
        let reason = refused(read_copy(dir.path(), &expected(&standby, 8)));
        assert!(reason.contains("chain"), "{reason}");
    }
}
