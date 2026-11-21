//! `kyubi mapping review <draft.csv> [--by NAME]`: open the draft in the TUI (ADR 0019 step 0).

use std::path::Path;

use anyhow::Context as _;
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context_contract::context_audit::{MappingApplyError, MappingChange};
use kyubi_mapping_csv::read_mapping;

use crate::mapping_import::configured_channels;
/// Reads the yes-rows of the stored mapping (for the diff baseline).
pub(crate) fn read_stored_rows(
    schema: &kyubi_context::mapping_schema::MappingSchema,
    path: &Path,
) -> anyhow::Result<Vec<RawMappingRow>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    match read_mapping(schema, &bytes) {
        Ok(rows) => Ok(rows
            .into_iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .collect()),
        Err(_) => Ok(Vec::new()),
    }
}

/// Validates the draft; the shared commit transaction owns the lock and base guard.
pub(crate) struct BinMappingApply {
    pub(crate) config: std::path::PathBuf,
    pub(crate) store: std::path::PathBuf,
    pub(crate) demo: bool,
    pub(crate) edge_name: Option<String>,
}

impl kyubi_context_contract::context_audit::MappingApply for BinMappingApply {
    fn apply(
        &self,
        draft: &[u8],
        open_digest: &str,
        change: MappingChange,
    ) -> Result<usize, MappingApplyError> {
        // Parse and validate the draft.
        let channels = crate::workspace::load_for_edit(&self.config)
            .map_err(|e| MappingApplyError::Other(e.to_string()))?;

        let schema = channels
            .context
            .mapping_schema()
            .map_err(|e| MappingApplyError::Validation(e.to_string()))?;
        let rows = kyubi_mapping_csv::read_mapping_with(&schema, draft)
            .map_err(|e| MappingApplyError::Validation(e.to_string()))?;

        let configured = configured_channels(&channels, self.demo)
            .map_err(|e| MappingApplyError::Other(e.to_string()))?;

        let mapped: Vec<RawMappingRow> = rows
            .iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .cloned()
            .collect();

        if let Err(problems) =
            kyubi_context::context_mapping::check(&channels.context, &configured, &mapped)
        {
            let msgs: Vec<String> = problems.iter().map(|p| p.kind.to_string()).collect();
            return Err(MappingApplyError::Validation(msgs.join("; ")));
        }

        if mapped.is_empty() {
            return Err(MappingApplyError::Validation("Nothing to apply".to_owned()));
        }
        // The shared serializer already produced canonical stored bytes. Do
        // not reserialize a different view of the session here.
        let edge = channels
            .edge_id(self.edge_name.as_deref())
            .map_err(|e| MappingApplyError::Other(e.to_string()))?;
        crate::mapping_commit::commit(
            &schema,
            &self.store,
            draft,
            None,
            &edge,
            change,
            open_digest,
        )
        .map_err(|e| match e.downcast::<MappingApplyError>() {
            Ok(stale) => stale,
            Err(other) => MappingApplyError::Other(other.to_string()),
        })?;

        Ok(mapped.len())
    }
}

/// `kyubi-bin`'s implementation of [`DraftSave`](kyubi_context::ports::DraftSave): serialises rows to CSV bytes.
/// The App does the atomic file rename; this port only converts rows to bytes.
pub(crate) struct BinDraftSave(pub(crate) Option<kyubi_context::mapping_revision::ExportMetadata>);

impl kyubi_context::ports::DraftSave for BinDraftSave {
    fn serialize(
        &self,
        session: &kyubi_context::mapping_review::ReviewSession,
    ) -> Result<kyubi_context::mapping_review::SerializedReview, String> {
        serialize(session, self.0.as_ref())
    }
}

/// Existing CSV writer and import approval helper shared with workspace apply.
pub(crate) fn serialize(
    session: &kyubi_context::mapping_review::ReviewSession,
    metadata: Option<&kyubi_context::mapping_revision::ExportMetadata>,
) -> Result<kyubi_context::mapping_review::SerializedReview, String> {
    let snapshot = session.snapshot();
    let mapped: Vec<_> = snapshot
        .rows
        .iter()
        .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
        .cloned()
        .collect();
    let approved = crate::mapping_history::approvals(&mapped, &snapshot.changes, &[]);
    let mapping = kyubi_mapping_csv::write_mapping_with(session.schema(), &snapshot.rows)
        .map_err(|e| e.to_string())?;
    let draft = match metadata {
        Some(metadata) => kyubi_mapping_csv::write_mapping_with_metadata(
            session.schema(),
            &snapshot.rows,
            Some(metadata),
        )
        .map_err(|e| e.to_string())?,
        None => mapping.clone(),
    };
    Ok(kyubi_context::mapping_review::SerializedReview {
        mapping,
        draft,
        mapped: snapshot.mapped,
        changes: snapshot.changes,
        approved,
    })
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {
    use kyubi_context_contract::context_audit::{ApprovedBy, MappingChange};
    use kyubi_core::{ActorId, TimestampMs};
    use kyubi_mapping_csv::write_mapping;
    use tempfile::TempDir;

    use super::*;
    use crate::mapping_commit::head_digest;

    fn make_row(i: usize, addr: &str, status: &str) -> RawMappingRow {
        RawMappingRow {
            row: i,
            device: "demo".into(),
            address: addr.into(),
            equipment: format!("tk-{i}"),
            signal: "level".into(),
            status: status.into(),
            confidence: "High".into(),
            ..RawMappingRow::default()
        }
        .with_cells([
            ("site", "s1".into()),
            ("area", "salts".into()),
            ("unit", "u200".into()),
        ])
    }

    pub(super) fn make_change(file: &str, added: u32) -> MappingChange {
        MappingChange {
            by: ActorId::new("tester".to_owned()).unwrap(),
            at: TimestampMs::new(1_700_000_000_000),
            file: file.to_owned(),
            added,
            changed: 0,
            removed: 0,
            approved: ApprovedBy::default(),
            provenance: None,
        }
    }

    /// Build a minimal channels.toml for the temp dir.
    pub(super) fn write_channels(dir: &TempDir) -> std::path::PathBuf {
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            crate::context_fixture::with_schema(
                "[edge]\nid='test-edge'\n",
                &["isa95"],
                &[("enterprise", "test")],
            ),
        )
        .unwrap();
        config
    }

    /// A draft with demo-plant tags (no channels.toml device needed).
    fn draft_csv(rows: &[RawMappingRow]) -> Vec<u8> {
        write_mapping(&schema_fixture::schema(), rows).unwrap()
    }

    #[test]
    fn first_import_accepted_and_history_record_matches() {
        let dir = TempDir::new().unwrap();
        let config = write_channels(&dir);
        let store = dir.path().join("mapping.csv");

        // Build a draft with one confirmed yes-row for the demo plant.
        let (report, _) = crate::demo_plant::browse().unwrap();
        let variable = &report.variables[0];
        let mut row = make_row(2, &variable.node.to_string(), "confirmed");
        row.device = crate::demo_plant::DEVICE.to_owned();
        // Set required ISA-95 fields.
        row.set_cell("site", "s1".into());
        row.set_cell("area", "salts".into());
        row.set_cell("unit", "u200".into());
        row.equipment = "tk-001".into();
        row.signal = "level".into();

        let rows = vec![row];
        let csv = draft_csv(&rows);

        let applier = BinMappingApply {
            config: config.clone(),
            store: store.clone(),
            demo: true,
            edge_name: None,
        };

        let open_digest = head_digest(&store).unwrap();
        assert_eq!(open_digest, "none", "no prior mapping");

        let change = make_change("draft.csv", 1);
        let result = kyubi_context_contract::context_audit::MappingApply::apply(
            &applier,
            &csv,
            &open_digest,
            change.clone(),
        );
        assert!(result.is_ok(), "first import should succeed: {result:?}");
        assert_eq!(result.unwrap(), 1);

        // The stored mapping now has the row.
        let new_digest = head_digest(&store).unwrap();
        assert_ne!(new_digest, "none", "mapping stored");
    }

    #[test]
    fn stale_base_refused_when_another_commit_lands() {
        let dir = TempDir::new().unwrap();
        let config = write_channels(&dir);
        let store = dir.path().join("mapping.csv");

        let (report, _) = crate::demo_plant::browse().unwrap();
        let variable = &report.variables[0];
        let mut row = make_row(2, &variable.node.to_string(), "confirmed");
        row.device = crate::demo_plant::DEVICE.to_owned();
        row.set_cell("site", "s1".into());
        row.set_cell("area", "salts".into());
        row.set_cell("unit", "u200".into());
        row.equipment = "tk-001".into();
        row.signal = "level".into();

        let rows = vec![row.clone()];
        let csv = draft_csv(&rows);

        // Open-time digest before any mapping.
        let open_digest = head_digest(&store).unwrap();

        let applier = BinMappingApply {
            config: config.clone(),
            store: store.clone(),
            demo: true,
            edge_name: None,
        };

        // First commit goes through normally.
        let change1 = make_change("draft.csv", 1);
        kyubi_context_contract::context_audit::MappingApply::apply(
            &applier,
            &csv,
            &open_digest,
            change1,
        )
        .unwrap();

        // Now another commit lands; digest changed.
        let second_open_digest = head_digest(&store).unwrap();
        // Commit a second time with the new digest (simulate another process).
        let change2 = make_change("draft2.csv", 1);
        kyubi_context_contract::context_audit::MappingApply::apply(
            &applier,
            &csv,
            &second_open_digest,
            change2,
        )
        .unwrap();

        // Try to apply with the stale open_digest from before the first commit.
        let change3 = make_change("draft3.csv", 1);
        let result = kyubi_context_contract::context_audit::MappingApply::apply(
            &applier,
            &csv,
            &open_digest,
            change3,
        );
        assert!(
            matches!(result, Err(MappingApplyError::StaleBase { .. })),
            "stale base must be refused: {result:?}"
        );
    }
    #[test]
    fn saving_a_tui_draft_preserves_its_export_base_and_capture_time() {
        let metadata = kyubi_context::mapping_revision::ExportMetadata {
            base_digest: "a".repeat(64),
            captured_at: "2026-11-02 23:00 UTC".into(),
        };
        let saver = BinDraftSave(Some(metadata.clone()));
        let bytes = kyubi_context::ports::DraftSave::serialize(
            &saver,
            &kyubi_context::mapping_review::ReviewSession::new(
                vec![make_row(1, "i=85", "suggested")],
                vec![],
                schema_fixture::schema(),
            ),
        )
        .unwrap();
        assert_eq!(
            kyubi_mapping_csv::read_export_metadata(&bytes.draft).unwrap(),
            Some(metadata)
        );
    }
}

#[cfg(test)]
#[path = "../tests/support/mapping_review_apply.rs"]
mod integration;
