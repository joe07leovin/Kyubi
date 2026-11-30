//! A mapping import as one recoverable transaction (ADR 0009; C04).
//!
//! Storing a new mapping has two durable effects that must agree: the new bundle becomes current
//! (activation), and one record is sealed in the mapping history (the audit). A crash between them
//! must leave, once the import is run again, exactly one audit event — never zero, never two.
//!
//! Before it activates anything, [`commit`] writes a marker naming the staged bundle, a digest of
//! its contents and the exact history record it will seal. It then switches the bundle in, seals
//! the audit, and only then removes the marker. [`reconcile`], run under the import lock at the
//! start of every import, finishes an interrupted one: it verifies the staged bundle, completes the
//! activation if it did not happen, seals the audit only if the history does not already end with
//! that record, and removes the marker.

use std::io::Write;
use std::path::Path;

use anyhow::{Context as _, anyhow};
use kyubi_context_contract::context_audit::{ApprovedBy, MappingChange, Provenance};
use kyubi_core::{ActorId, EdgeId, TimestampMs};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::mapping_bundle::Bundle;
use crate::{mapping_bundle, mapping_history};

/// The record of an import that has staged a bundle but has not yet finished. It holds the three
/// identities the review names — a stable id, the bundle identity and a content digest — and the
/// exact history record, so recovery can seal precisely the same one.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    /// Unique id of this import (time and digest); recovery reuses it from the marker, so a retry
    /// seals the same record, while a later re-import of identical content gets a new one.
    id: String,
    /// The staged bundle folder (bundle identity).
    bundle: String,
    /// Hex SHA-256 of the stored mapping bytes (content digest).
    digest: String,
    /// Complete workspace digest; absent in legacy markers.
    #[serde(default)]
    revision_digest: Option<String>,
    /// The edge whose mapping history records the import.
    edge: String,
    /// Who imported it.
    by: String,
    /// When it was stored (wall time, ms).
    at: i64,
    /// The imported file's last part.
    file: String,
    /// Tags newly mapped.
    added: u32,
    /// Tags mapped before, with a different meaning now.
    changed: u32,
    /// Tags no longer mapped.
    removed: u32,
    /// Rows approved on their own line.
    approved_row: u32,
    /// Rows approved by the Equipment summary.
    approved_equipment_summary: u32,
    /// Rows approved by a pattern rule.
    approved_site_rule: u32,
}

impl Pending {
    fn of(bundle: &str, digest: &str, edge: &EdgeId, change: &MappingChange) -> Self {
        Self {
            id: format!("{}-{}", change.at.get(), digest.get(..16).unwrap_or(digest)),
            bundle: bundle.to_owned(),
            digest: digest.to_owned(),
            revision_digest: None,
            edge: edge.to_string(),
            by: change.by.to_string(),
            at: change.at.get(),
            file: change.file.clone(),
            added: change.added,
            changed: change.changed,
            removed: change.removed,
            approved_row: change.approved.row,
            approved_equipment_summary: change.approved.equipment_summary,
            approved_site_rule: change.approved.site_rule,
        }
    }

    /// The exact history record this import seals.
    fn change(&self) -> anyhow::Result<MappingChange> {
        Ok(MappingChange {
            by: ActorId::new(self.by.clone()).map_err(|e| anyhow!("marker actor: {e}"))?,
            at: TimestampMs::new(self.at),
            file: self.file.clone(),
            added: self.added,
            changed: self.changed,
            removed: self.removed,
            approved: ApprovedBy {
                row: self.approved_row,
                equipment_summary: self.approved_equipment_summary,
                site_rule: self.approved_site_rule,
            },
            provenance: Some(Provenance {
                transaction: self.id.clone(),
                bundle: self.bundle.clone(),
                digest: self
                    .revision_digest
                    .as_ref()
                    .unwrap_or(&self.digest)
                    .clone(),
            }),
        })
    }

    fn edge(&self) -> anyhow::Result<EdgeId> {
        EdgeId::new(self.edge.clone()).map_err(|e| anyhow!("marker edge: {e}"))
    }
}

/// Hex SHA-256 of `bytes`.
pub fn digest_of(bytes: &[u8]) -> String {
    kyubi_fs::hex::encode(&Sha256::digest(bytes))
}

/// Current mapping content digest, or `none` only when no mapping exists.
pub fn head_digest(store: &Path) -> anyhow::Result<String> {
    let held = mapping_bundle::current(store)?;
    match std::fs::read(&held.mapping) {
        Ok(bytes) => Ok(digest_of(&bytes)),
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && mapping_bundle::current_name(store)?.is_none() =>
        {
            Ok("none".to_owned())
        }
        Err(e) => Err(e).context("cannot read stored mapping head"),
    }
}

/// The same stale-base check is used for read-only previews and transactions.
pub fn check_base(
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    expected: &str,
    mapping: &[u8],
) -> anyhow::Result<()> {
    let current = head_digest(store)?;
    if current == "none" || current == expected {
        return Ok(());
    }
    let confirmed =
        |bytes: &[u8]| -> anyhow::Result<Vec<kyubi_context::mapping_rules::RawMappingRow>> {
            Ok(kyubi_mapping_csv::read_mapping(schema, bytes)?
                .into_iter()
                .filter(|r| r.status == "confirmed")
                .collect())
        };
    let held = mapping_bundle::current(store)?;
    let before = confirmed(&std::fs::read(&held.mapping)?)?;
    let after = confirmed(mapping)?;
    let changes = kyubi_context::mapping_diff::diff_mappings(schema, &before, &after);
    let lost = if changes.removed.is_empty() {
        "  (none)".to_owned()
    } else {
        changes
            .removed
            .iter()
            .map(|r| format!("  - {r} [{}]", r.tag.address))
            .collect::<Vec<_>>()
            .join("\n")
    };
    Err(
        kyubi_context_contract::context_audit::MappingApplyError::StaleBase {
            stored: current,
            expected: expected.to_owned(),
            lost,
        }
        .into(),
    )
}

/// Stores `mapping` (and `rules`) as a new bundle and seals the audit as one recoverable unit.
/// Returns the new current bundle. On a failure after the bundle is activated, the marker is left
/// in place so the next import completes the audit; the error says so.
pub fn commit(
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    edge: &EdgeId,
    change: MappingChange,
    expected_base: &str,
) -> anyhow::Result<Bundle> {
    commit_inner(
        schema,
        store,
        mapping,
        rules,
        edge,
        change,
        expected_base,
        None,
    )
}

/// Collection bytes and both collection/config bases are checked under the
/// same lock as mapping activation; the original connection file is not edited.
pub struct CollectionCommit<'a> {
    /// The configuration the collection belongs to.
    pub config: &'a Path,
    /// The collection head the change was made against.
    pub expected: &'a str,
    /// The new collection bytes.
    pub bytes: &'a [u8],
}

#[allow(clippy::too_many_arguments)]
/// Commits a mapping (and optionally a collection) change under the destination lock.
pub fn commit_inner(
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    edge: &EdgeId,
    change: MappingChange,
    expected_base: &str,
    collection: Option<CollectionCommit<'_>>,
) -> anyhow::Result<Bundle> {
    commit_inner_checked(
        schema,
        store,
        mapping,
        rules,
        edge,
        change,
        expected_base,
        collection,
        || Ok(()),
    )
}

/// Recheck application-owned approval context under the existing revision lock,
/// before staging or sealing this proposal. Prior pending work is reconciled first.
#[allow(clippy::too_many_arguments)]
pub fn commit_inner_checked(
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    edge: &EdgeId,
    change: MappingChange,
    expected_base: &str,
    collection: Option<CollectionCommit<'_>>,
    check: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<Bundle> {
    if let Some(parent) = store.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let lock = crate::files::lock_destination(store)?;
    commit_holding(
        &lock,
        schema,
        store,
        mapping,
        rules,
        edge,
        change,
        expected_base,
        collection,
        check,
    )
}

/// [`commit_inner_checked`] under a lock the caller already holds on `store` (taken before it
/// read what it reviewed): no gap in which another writer, or a child process that still holds
/// a copy of the released lock, could come between the review and the write.
///
/// # Errors
/// As [`commit_inner_checked`]; a lock that is not `store`'s is refused.
#[allow(clippy::too_many_arguments)]
pub fn commit_holding(
    lock: &crate::files::DestinationLock,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    edge: &EdgeId,
    change: MappingChange,
    expected_base: &str,
    collection: Option<CollectionCommit<'_>>,
    check: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<Bundle> {
    // A full disk is said by the mapping store's owner, with what it means for the change.
    held(
        lock,
        schema,
        store,
        mapping,
        rules,
        edge,
        change,
        expected_base,
        collection,
        check,
    )
    .map_err(|error| crate::run_disk::owned(error, "mapping store", FULL_OUTCOME))
}

/// What a full disk means for a mapping change, said by the mapping store.
const FULL_OUTCOME: &str = concat!(
    "the change is not active; an activated bundle's audit is completed by the next save ",
    "once there is room"
);

#[allow(clippy::too_many_arguments)]
fn held(
    lock: &crate::files::DestinationLock,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    store: &Path,
    mapping: &[u8],
    rules: Option<&[u8]>,
    edge: &EdgeId,
    change: MappingChange,
    expected_base: &str,
    collection: Option<CollectionCommit<'_>>,
    check: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<Bundle> {
    anyhow::ensure!(
        lock.holds(store),
        "the lock held is not the lock of {}",
        store.display()
    );
    reconcile(store, &mut std::io::sink())?;
    check()?;
    check_base(schema, store, expected_base, mapping)?;
    if let Some(update) = &collection {
        let current = crate::workspace::collection_head(update.config, store)?;
        if current != update.expected {
            return Err(anyhow!(
                "collection configuration changed; refresh the workspace (expected {}, stored {})",
                update.expected,
                current
            ));
        }
        crate::workspace::validate_collection(update.config, update.bytes)?;
    }
    verify_active(store)?;
    let name = match &collection {
        Some(update) => mapping_bundle::stage_revision(store, mapping, rules, Some(update.bytes))?,
        None => mapping_bundle::stage(store, mapping, rules)?,
    };
    let digest = digest_of(mapping);
    let mut marker = Pending::of(&name, &digest, edge, &change);
    marker.revision_digest = mapping_bundle::revision_digest(store, &name)?;
    if let Some(digest) = &marker.revision_digest {
        marker.id = format!(
            "{}-{}-{}",
            change.at.get(),
            digest.get(..16).unwrap_or(digest),
            name
        );
    }
    let bytes = serde_json::to_vec(&marker).context("cannot serialise the import marker")?;
    mapping_bundle::write_marker(store, &bytes)?;
    // Activation, then the audit. The marker stays until both are durable.
    mapping_bundle::switch(store, &name)?;
    let dir = mapping_history::dir_beside(store);
    mapping_history::append(&dir, edge, marker.change()?).with_context(|| {
        format!(
            "the mapping was stored but its history record was not sealed; run the import again to finish it ({})",
            dir.display()
        )
    })?;
    mapping_bundle::remove_marker(store)?;
    mapping_bundle::current(store)
}

/// Finishes an import interrupted between activation and its audit. Does nothing when there is no
/// marker. Writes a line to `out` when it completed one.
pub fn reconcile(store: &Path, out: &mut dyn Write) -> anyhow::Result<()> {
    let Some(bytes) = mapping_bundle::read_marker(store)? else {
        return Ok(());
    };
    let pending: Pending =
        serde_json::from_slice(&bytes).context("the import marker is unreadable")?;

    // The staged bundle must be whole before it can be made current; staging flushes it before the
    // marker is written, so a present marker with a missing file means staging never finished.
    let mapping = mapping_bundle::mapping_path(store, &pending.bundle);
    let staged = match std::fs::read(&mapping) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if pending.revision_digest.is_some() {
                return Err(anyhow!(
                    "interrupted workspace mapping is missing; restore the staged revision before recovery"
                ));
            }
            mapping_bundle::remove_marker(store)?;
            return Ok(());
        }
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", mapping.display())),
    };
    if digest_of(&staged) != pending.digest {
        return Err(anyhow!(
            "the interrupted import's bundle {} does not match its recorded digest; restore it or remove {}",
            pending.bundle,
            mapping_bundle::marker_path(store).display()
        ));
    }

    if mapping_bundle::revision_digest(store, &pending.bundle)? != pending.revision_digest {
        return Err(anyhow!(
            "the interrupted workspace revision does not match its recorded digest; restore it before recovery"
        ));
    }

    // Activation: make the bundle current if the switch did not happen before the crash.
    if mapping_bundle::current_name(store)?.as_deref() != Some(pending.bundle.as_str()) {
        mapping_bundle::switch(store, &pending.bundle)?;
    }

    // Exactly one audit: seal the record only if the history does not already end with it.
    let change = pending.change()?;
    let edge = pending.edge()?;
    let dir = mapping_history::dir_beside(store);
    if mapping_history::last(&dir)?.as_ref() != Some(&change) {
        mapping_history::append(&dir, &edge, change)?;
    }
    mapping_bundle::remove_marker(store)?;
    writeln!(
        out,
        "Finished an import that was interrupted before it was recorded (bundle {}).",
        pending.bundle
    )?;
    Ok(())
}

/// A workspace reader fails closed on mismatched mapping/collection/audit.
pub fn verify_active(store: &Path) -> anyhow::Result<()> {
    let Some(name) = mapping_bundle::current_name(store)? else {
        return Ok(());
    };
    let revision = mapping_bundle::revision_digest(store, &name)?;
    let mapping_digest = if revision.is_none() {
        head_digest(store)?
    } else {
        String::new()
    };
    verify_captured(store, &name, &mapping_digest, revision.as_deref())
}

/// Verify a captured bundle against its independently sealed history.
pub(crate) fn verify_captured(
    store: &Path,
    name: &str,
    mapping_digest: &str,
    revision: Option<&str>,
) -> anyhow::Result<()> {
    let audit = mapping_history::last(&mapping_history::dir_beside(store))?;
    kyubi_config::workspace_snapshot::verify_provenance(
        name,
        mapping_digest,
        revision,
        audit
            .as_ref()
            .and_then(|change| change.sealed_bundle())
            .map(Into::into)
            .as_ref(),
    )?;
    Ok(())
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {

    use super::*;

    pub(super) fn edge() -> EdgeId {
        EdgeId::new("edge-test").unwrap()
    }

    pub(super) fn change(file: &str, added: u32) -> MappingChange {
        MappingChange {
            by: ActorId::new("tester").unwrap(),
            at: TimestampMs::new(1_700_000_000_000),
            file: file.to_owned(),
            added,
            changed: 0,
            removed: 0,
            approved: ApprovedBy {
                row: added,
                ..ApprovedBy::default()
            },
            provenance: None,
        }
    }

    /// Every record in the history, newest last.
    pub(super) fn history(store: &Path) -> Vec<MappingChange> {
        let dir = mapping_history::dir_beside(store);
        let reader = crate::log_view::open(&dir, &Default::default()).unwrap();
        reader
            .rows_since_blocking(None, kyubi_core::Limit::new(1000).unwrap())
            .unwrap()
            .iter()
            .map(|e| {
                match e
                    .record()
                    .open::<kyubi_context_contract::context_audit::MappingChange>()
                    .map(Result::unwrap)
                {
                    Some(c) => c.clone(),
                    None => panic!("not a MappingChange"),
                }
            })
            .collect()
    }

    #[test]
    fn a_clean_commit_activates_the_bundle_seals_one_audit_and_clears_the_marker() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let bundle = commit(
            &schema_fixture::schema(),
            &store,
            b"m1",
            Some(b"r1"),
            &edge(),
            change("one.csv", 1),
            "none",
        )
        .unwrap();
        assert_eq!(std::fs::read(&bundle.mapping).unwrap(), b"m1");
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
        assert_eq!(history(&store).len(), 1);
    }

    #[test]
    fn the_audit_names_the_bundle_its_digest_and_a_transaction_unique_to_each_import() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        commit(
            &schema_fixture::schema(),
            &store,
            b"m1",
            None,
            &edge(),
            change("one.csv", 1),
            "none",
        )
        .unwrap();
        let first = mapping_bundle::current_name(&store).unwrap().unwrap();
        let mut again = change("two.csv", 1);
        again.at = TimestampMs::new(again.at.get() + 1);
        commit(
            &schema_fixture::schema(),
            &store,
            b"m1",
            None,
            &edge(),
            again,
            &digest_of(b"m1"),
        )
        .unwrap();
        let second = mapping_bundle::current_name(&store).unwrap().unwrap();
        let entries = history(&store);
        let p: Vec<&Provenance> = entries
            .iter()
            .map(|c| c.provenance.as_ref().expect("provenance"))
            .collect();
        assert_eq!(p[0].digest, digest_of(b"m1"));
        assert_eq!(p[0].digest, p[1].digest, "same content, same digest");
        assert_eq!(p[0].bundle, first);
        assert_eq!(p[1].bundle, second);
        assert_ne!(p[0].transaction, p[1].transaction);
    }

    /// Stages a bundle and writes the marker, but stops before activation or the audit, exactly as a
    /// crash in `commit` would. Returns the staged bundle name.
    fn interrupt_before_switch(
        store: &Path,
        mapping: &[u8],
        ch: &MappingChange,
    ) -> (String, MappingChange) {
        let name = mapping_bundle::stage(store, mapping, Some(b"r")).unwrap();
        let marker = Pending::of(&name, &digest_of(mapping), &edge(), ch);
        mapping_bundle::write_marker(store, &serde_json::to_vec(&marker).unwrap()).unwrap();
        (name, marker.change().unwrap())
    }

    #[test]
    fn recovery_after_a_crash_before_activation_completes_the_import_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let ch = change("one.csv", 2);
        let (name, ch) = interrupt_before_switch(&store, b"m1", &ch);
        // Not yet current, no audit.
        assert!(mapping_bundle::current_name(&store).unwrap().is_none());

        let mut out = Vec::new();
        reconcile(&store, &mut out).unwrap();
        assert_eq!(
            mapping_bundle::current_name(&store).unwrap().as_deref(),
            Some(name.as_str())
        );
        assert_eq!(history(&store), [ch]);
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());

        // Running reconcile again is a no-op: still exactly one audit.
        reconcile(&store, &mut Vec::new()).unwrap();
        assert_eq!(history(&store).len(), 1);
    }

    #[test]
    fn recovery_after_a_crash_between_activation_and_the_audit_seals_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let ch = change("one.csv", 3);
        let (name, ch) = interrupt_before_switch(&store, b"m1", &ch);
        // Activation happened, but the crash was before the audit.
        mapping_bundle::switch(&store, &name).unwrap();

        reconcile(&store, &mut Vec::new()).unwrap();
        assert_eq!(history(&store), [ch]);
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
    }

    #[test]
    fn recovery_after_a_crash_between_the_audit_and_the_marker_removal_does_not_duplicate_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        let ch = change("one.csv", 4);
        let (name, ch) = interrupt_before_switch(&store, b"m1", &ch);
        mapping_bundle::switch(&store, &name).unwrap();
        // The audit was sealed, but the marker was not removed before the crash.
        mapping_history::append(&mapping_history::dir_beside(&store), &edge(), ch.clone()).unwrap();

        reconcile(&store, &mut Vec::new()).unwrap();
        assert_eq!(
            history(&store),
            [ch],
            "the audit is not sealed a second time"
        );
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
    }

    #[test]
    fn a_crash_before_staging_finished_drops_the_marker_without_activating() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        // A marker that names a bundle whose files were never written.
        let marker = Pending::of("0001", &digest_of(b"m1"), &edge(), &change("one.csv", 1));
        mapping_bundle::write_marker(&store, &serde_json::to_vec(&marker).unwrap()).unwrap();
        reconcile(&store, &mut Vec::new()).unwrap();
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
        assert!(mapping_bundle::current_name(&store).unwrap().is_none());
        assert!(!mapping_history::dir_beside(&store).exists());
    }
    #[test]
    fn stale_commit_cannot_stage_activate_or_write_history() {
        use kyubi_context::mapping_rules::RawMappingRow;
        let row = |address: &str| RawMappingRow {
            device: "plc".into(),
            address: address.into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        let first =
            kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &[row("A")]).unwrap();
        let second =
            kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &[row("A"), row("B")])
                .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("mapping.csv");
        commit(
            &schema_fixture::schema(),
            &store,
            &first,
            None,
            &edge(),
            change("first.csv", 1),
            "none",
        )
        .unwrap();
        let base = head_digest(&store).unwrap();
        commit(
            &schema_fixture::schema(),
            &store,
            &second,
            None,
            &edge(),
            change("second.csv", 1),
            &base,
        )
        .unwrap();
        let head = head_digest(&store).unwrap();
        let count = history(&store).len();
        let err = commit(
            &schema_fixture::schema(),
            &store,
            &first,
            None,
            &edge(),
            change("old.csv", 0),
            &base,
        )
        .unwrap_err();
        let text = err.to_string();
        assert!(
            text.contains("re-export") && text.contains("B (plc)"),
            "{text}"
        );
        assert_eq!(head_digest(&store).unwrap(), head);
        assert_eq!(history(&store).len(), count);
        assert!(mapping_bundle::read_marker(&store).unwrap().is_none());
        // The lock lives in commit, so the stale check and activation share it.
        let held = crate::files::lock_destination(&store).unwrap();
        assert!(
            commit(
                &schema_fixture::schema(),
                &store,
                &second,
                None,
                &edge(),
                change("locked.csv", 0),
                &head
            )
            .is_err()
        );
        // The lock the caller took before it read what it reviewed is used as it is: nothing
        // is taken again, so no other holder of a copy of it can come in between.
        let other = store.with_file_name("other.csv");
        let wrong = crate::files::lock_destination(&other).unwrap();
        assert!(
            commit_holding(
                &wrong,
                &schema_fixture::schema(),
                &store,
                &second,
                None,
                &edge(),
                change("wrong lock.csv", 0),
                &head,
                None,
                || Ok(()),
            )
            .unwrap_err()
            .to_string()
            .contains("not the lock of")
        );
        commit_holding(
            &held,
            &schema_fixture::schema(),
            &store,
            &second,
            None,
            &edge(),
            change("held.csv", 0),
            &head,
            None,
            || Ok(()),
        )
        .unwrap();
        assert_eq!(
            history(&store).len(),
            count + 1,
            "the held lock's commit is recorded"
        );
    }

    #[test]
    fn a_full_mapping_store_is_said_in_one_plain_sentence() {
        let full = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::StorageFull));
        let said = crate::run_disk::owned(full, "mapping store", FULL_OUTCOME);
        let said = said
            .downcast_ref::<kyubi_fs::free_space::Full>()
            .map(ToString::to_string)
            .unwrap();
        let words: Vec<&str> = said.split(' ').collect();
        assert!(!words.contains(&""), "a run of spaces in {said:?}");
        assert_eq!(
            words.join(" "),
            "the disk holding the mapping store is full: the change is not active; an activated \
             bundle's audit is completed by the next save once there is room"
        );
    }
}

#[cfg(test)]
#[path = "../tests/support/workspace_recovery.rs"]
mod workspace_recovery;
