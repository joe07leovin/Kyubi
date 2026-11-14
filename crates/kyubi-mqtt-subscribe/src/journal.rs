//! One durable, unconfirmed source batch; it never advances the confirmed cursor.
use kyubi_core::adapter_source::{SourceFailure, SourceResult};
use kyubi_source_position::Positions;
use sha2::{Digest, Sha256};
use std::{num::NonZeroUsize, path::Path};

/// Package-owned limits for the checkpoint and one unconfirmed observation batch.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayPolicy {
    /// Largest checkpoint token admitted by the host.
    pub position_bytes: NonZeroUsize,
    /// Largest serialized pending batch, independently bounded on read and write.
    pub pending_bytes: NonZeroUsize,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    sequence: u64,
    batch: SourceResult,
    sha256: String,
}
fn digest(sequence: u64, batch: &SourceResult) -> Result<String, SourceFailure> {
    let bytes = serde_json::to_vec(&(sequence, batch)).map_err(|_| SourceFailure::Configuration)?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
pub(crate) struct Journal {
    store: Positions,
    progress: Positions,
    key: String,
    confirmed: u64,
    pending: Option<Pending>,
    offered: bool,
    position_bytes: usize,
    _lease: kyubi_fs::FileLease,
}
impl Journal {
    pub fn open(
        root: &Path,
        key: String,
        resume: Option<&str>,
        policy: &ReplayPolicy,
    ) -> Result<Self, SourceFailure> {
        if !root.is_absolute() {
            return Err(SourceFailure::Configuration);
        }
        kyubi_fs::create_dir_durable(root).map_err(|_| SourceFailure::Unreachable)?;
        kyubi_fs::private_directory(root).map_err(|_| SourceFailure::Unreachable)?;
        let lease = kyubi_fs::FileLease::acquire(&root.join("pending-source"))
            .map_err(|_| SourceFailure::Unreachable)?;
        let store = Positions::new(root, policy.pending_bytes.get());
        let progress = Positions::new(root, policy.position_bytes.get());
        let confirmed = resume
            .map(|token| {
                kyubi_core::source_position::validate_token(token, policy.position_bytes.get())
                    .map_err(|_| SourceFailure::Configuration)?;
                token
                    .parse::<u64>()
                    .map_err(|_| SourceFailure::Configuration)
            })
            .transpose()?
            .unwrap_or(0);
        let cached = progress
            .load(&format!("{key}/confirmed"))
            .map_err(|_| SourceFailure::Uncertain)?
            .map(|text| {
                text.parse::<u64>()
                    .map_err(|_| SourceFailure::Configuration)
            })
            .transpose()?
            .unwrap_or(0);
        // A confirmed local cache cannot substitute for absent/older WAL evidence.
        if cached > confirmed {
            return Err(SourceFailure::Configuration);
        }
        let pending: Option<Pending> = store
            .load(&format!("{key}/pending"))
            .map_err(|_| SourceFailure::Uncertain)?
            .map(|text| serde_json::from_str(&text).map_err(|_| SourceFailure::Configuration))
            .transpose()?
            .flatten();
        let mut journal = Self {
            store,
            progress,
            key,
            confirmed,
            pending,
            offered: false,
            position_bytes: policy.position_bytes.get(),
            _lease: lease,
        };
        if let Some(pending) = &journal.pending {
            if !matches!(pending.batch, SourceResult::Events { .. })
                || pending.sha256 != digest(pending.sequence, &pending.batch)?
            {
                return Err(SourceFailure::Configuration);
            }
            if pending.sequence <= confirmed {
                journal.clear_pending()?; // Open's verified WAL token reconciles a lost receipt.
            } else if confirmed.checked_add(1) != Some(pending.sequence) {
                return Err(SourceFailure::Configuration);
            }
        }
        Ok(journal)
    }
    fn clear_pending(&mut self) -> Result<(), SourceFailure> {
        self.store
            .save(&format!("{}/pending", self.key), "null")
            .map_err(|_| SourceFailure::Uncertain)?;
        self.pending = None;
        Ok(())
    }
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn ready(&self) -> Result<(), SourceFailure> {
        if self.offered {
            Err(SourceFailure::Configuration)
        } else {
            Ok(())
        }
    }
    pub fn cached(&mut self) -> Result<Option<SourceResult>, SourceFailure> {
        self.ready()?;
        Ok(self.pending.as_ref().map(|pending| {
            self.offered = true;
            SourceResult::Positioned {
                batch: Box::new(pending.batch.clone()),
                token: pending.sequence.to_string(),
            }
        }))
    }
    pub fn offer(&mut self, batch: SourceResult) -> Result<SourceResult, SourceFailure> {
        self.ready()?;
        if !matches!(batch, SourceResult::Events { .. }) {
            return Err(SourceFailure::Configuration);
        }
        let sequence = self.confirmed.checked_add(1).ok_or(SourceFailure::Budget)?;
        kyubi_core::source_position::validate_token(&sequence.to_string(), self.position_bytes)
            .map_err(|_| SourceFailure::Budget)?;
        let pending = Pending {
            sequence,
            sha256: digest(sequence, &batch)?,
            batch,
        };
        let text =
            serde_json::to_string(&Some(&pending)).map_err(|_| SourceFailure::Configuration)?;
        self.store
            .save(&format!("{}/pending", self.key), &text)
            .map_err(|_| SourceFailure::Uncertain)?;
        self.pending = Some(pending);
        self.cached()?.ok_or(SourceFailure::Configuration)
    }
    pub fn sealed_through(&mut self, token: &str) -> Result<(), SourceFailure> {
        let pending = self
            .pending
            .as_ref()
            .filter(|p| self.offered && p.sequence.to_string() == token)
            .ok_or(SourceFailure::Configuration)?;
        // This is the only confirmed-position write; pending observations are not progress.
        self.progress
            .save(&format!("{}/confirmed", self.key), token)
            .map_err(|_| SourceFailure::Uncertain)?;
        self.confirmed = pending.sequence;
        self.clear_pending()?;
        self.offered = false;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    fn policy() -> ReplayPolicy {
        ReplayPolicy {
            position_bytes: 32.try_into().unwrap(),
            pending_bytes: 4096.try_into().unwrap(),
        }
    }
    fn batch() -> SourceResult {
        SourceResult::Events {
            events: vec![kyubi_core::adapter_source::WireEvent::Loss { cause: 1 }],
            link: kyubi_core::operations::LinkState::Down,
            finished: false,
            issue: None,
        }
    }
    #[test]
    fn pending_data_replays_but_only_a_receipt_commits_progress() {
        let dir = tempfile::tempdir().unwrap();
        let mut journal = Journal::open(dir.path(), "owner".into(), None, &policy()).unwrap();
        let offered = journal.offer(batch()).unwrap();
        assert!(journal.progress.load("owner/confirmed").unwrap().is_none());
        assert!(journal.sealed_through("wrong").is_err());
        assert!(journal.ready().is_err());
        drop(journal);
        let mut journal = Journal::open(dir.path(), "owner".into(), None, &policy()).unwrap();
        let replayed = journal.cached().unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(offered).unwrap(),
            serde_json::to_value(replayed).unwrap()
        );
        journal.sealed_through("1").unwrap();
        assert!(journal.sealed_through("1").is_err());
        assert_eq!(
            journal.progress.load("owner/confirmed").unwrap().as_deref(),
            Some("1")
        );
        drop(journal);
        assert!(Journal::open(dir.path(), "owner".into(), None, &policy()).is_err());
        let mut journal = Journal::open(dir.path(), "owner".into(), Some("1"), &policy()).unwrap();
        journal.offer(batch()).unwrap();
        drop(journal);
        let mut journal = Journal::open(dir.path(), "owner".into(), Some("2"), &policy()).unwrap();
        assert!(journal.cached().unwrap().is_none());
        assert_eq!(
            journal.progress.load("owner/confirmed").unwrap().as_deref(),
            Some("1")
        );
    }
    #[test]
    fn changed_pending_payload_is_refused_and_cache_never_overrides_wal() {
        let dir = tempfile::tempdir().unwrap();
        let mut journal = Journal::open(dir.path(), "owner".into(), None, &policy()).unwrap();
        journal.offer(batch()).unwrap();
        let mut pending = journal.pending.clone().unwrap();
        pending.batch = SourceResult::Events {
            events: vec![],
            link: kyubi_core::operations::LinkState::Down,
            finished: false,
            issue: None,
        };
        journal
            .store
            .save(
                "owner/pending",
                &serde_json::to_string(&Some(pending)).unwrap(),
            )
            .unwrap();
        drop(journal);
        assert!(Journal::open(dir.path(), "owner".into(), None, &policy()).is_err());
    }
}
