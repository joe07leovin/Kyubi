//! The mapping history: each `mapping import` that stores a mapping appends one record to the
//! edge's hash-chained `<edge>/mapping` log, kept in `mapping-history/` beside the stored mapping
//! (ADR 0009, decision 4). A correction is a new import, never an edit.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, anyhow};
use kyubi_context::mapping_diff::MappingChanges;
use kyubi_context::mapping_review::EQUIPMENT_SUMMARY_APPROVAL as APPROVED_VIA;
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_context::mapping_workbook::RuleLine;
use kyubi_context_contract::context_audit::{ApprovedBy, MappingChange};
use kyubi_core::{ActorId, EdgeId, LogId, LogStore as _, Record};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};

use crate::log_view::NoAlarms;

/// The folder of the history log beside `store` (the stored mapping file).
pub fn dir_beside(store: &Path) -> PathBuf {
    store.with_file_name("mapping-history")
}

/// Who is importing: `--by`, else the operating system user.
pub fn who(by: Option<&str>) -> anyhow::Result<ActorId> {
    let name = by
        .map(str::to_owned)
        .or_else(|| std::env::var("USER").ok())
        .or_else(|| std::env::var("USERNAME").ok())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| anyhow!("cannot tell who is importing: pass --by <name>"))?;
    ActorId::new(name).map_err(|e| anyhow!("--by: {e}"))
}

/// How the Yes rows this import added or changed were approved. A row counts once, under the
/// first that applies: its machine's Yes on the Equipment summary, a Yes pattern rule that matches its
/// PLC tag, else its own answer.
pub fn approvals(
    mapped: &[RawMappingRow],
    changes: &MappingChanges,
    rules: &[RuleLine],
) -> ApprovedBy {
    let touched: HashSet<(&str, &str)> = changes
        .added
        .iter()
        .map(|t| &t.tag)
        .chain(changes.changed.iter().map(|t| &t.tag))
        .map(|t| (t.device.as_str(), t.address.as_str()))
        .collect();
    let needles: Vec<String> = rules
        .iter()
        .filter(|l| l.status == kyubi_context::mapping_rules::MappingStatus::Confirmed)
        .map(|l| l.rule.contains.to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    let mut approved = ApprovedBy::default();
    for row in mapped {
        if !touched.contains(&(row.device.as_str(), row.address.as_str())) {
            continue;
        }
        let tag = row.source_name().to_lowercase();
        if row.reason == APPROVED_VIA {
            approved.equipment_summary += 1;
        } else if needles.iter().any(|n| tag.contains(n.as_str())) {
            approved.site_rule += 1;
        } else {
            approved.row += 1;
        }
    }
    approved
}

/// The history entry for an import of `file` that stored `changes`.
pub fn change_of_at(
    by: ActorId,
    file: &Path,
    changes: &MappingChanges,
    approved: ApprovedBy,
    at: kyubi_core::TimestampMs,
) -> MappingChange {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    MappingChange {
        by,
        at,
        file: file.file_name().map_or_else(
            || file.display().to_string(),
            |n| n.to_string_lossy().into(),
        ),
        added: count(changes.added.len()),
        changed: count(changes.changed.len()),
        removed: count(changes.removed.len()),
        approved,
        provenance: None,
    }
}

/// Seals `change` in the `<edge>/mapping` log in `dir`, creating the log on the first import.
/// Returns once the record is durable.
pub fn append(dir: &Path, edge: &EdgeId, change: MappingChange) -> anyhow::Result<()> {
    append_records(dir, edge, vec![Record::of(&change)?])
}

/// Seals `records` in the `<edge>/mapping` log in `dir`, in one batch; durable on return.
pub fn append_records(dir: &Path, edge: &EdgeId, records: Vec<Record>) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot create the mapping history folder {}", dir.display()))?;
    let config = crate::at_rest::chosen(WalConfig::builder(
        dir,
        LogId::mapping(edge.clone()),
        LogMode::Sealing,
        Arc::new(NoAlarms),
    ))
    .build()
    .map_err(|e| anyhow!("{e}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .context("cannot start the mapping history writer")?;
    runtime.block_on(async {
        let mut wal = WalWriter::<Sealing>::open(config)
            .await
            .with_context(|| format!("cannot open the mapping history at {}", dir.display()))?;
        let sealed = wal.append(records).await;
        let closed = wal.close().await;
        sealed.map_err(|e| anyhow!("cannot record the import in the mapping history: {e}"))?;
        closed.map_err(|e| anyhow!("cannot finish the mapping history: {e}"))
    })
}

/// The last import recorded in the history in `dir`, or `None` if no history exists yet. Used to
/// recognise an import whose history record was already sealed, so recovery never seals it twice.
pub fn last(dir: &Path) -> anyhow::Result<Option<MappingChange>> {
    // Only the import's value is read here, never its site: the owners that place an old site
    // are not needed to open it, so none are passed.
    // A group confirmation's parts (`NamesConfirmed`) are sealed just before their change; a
    // crash between leaves them last, so the last change is looked for past them.
    // The last record says how far back to look: a part names how many parts it belongs to.
    let within = |n: usize| {
        kyubi_wal::tail::last_record_within::<MappingChange>(
            dir,
            kyubi_core::LogKind::Mapping,
            Default::default(),
            &kyubi_core::KindOwners::default(),
            n,
            crate::at_rest::chosen,
        )
    };
    match within(1) {
        Ok(found) => Ok(found.map(|(_, change)| change)),
        Err(refused) => {
            let part = kyubi_wal::tail::last_record_within::<
                kyubi_context::names_confirmed::NamesConfirmed,
            >(
                dir,
                kyubi_core::LogKind::Mapping,
                Default::default(),
                &kyubi_core::KindOwners::default(),
                1,
                crate::at_rest::chosen,
            )
            .map_err(|_| refused)?;
            // A crash part-way and a retry can leave more parts than one confirmation has:
            // the look-back widens over them until the change before them is found.
            let mut n = part.map_or(1, |(_, p)| p.parts as usize).saturating_add(1);
            loop {
                match within(n) {
                    Ok(found) => return Ok(found.map(|(_, change)| change)),
                    Err(e) if n >= u32::MAX as usize / 2 => return Err(e.into()),
                    Err(_) => n = n.saturating_mul(2),
                }
            }
        }
    }
}

/// One line of the history, for people.
pub fn describe(change: &MappingChange) -> String {
    let a = &change.approved;
    format!(
        "mapping import by {} of {}: {} added, {} changed, {} removed; approved by {} row, {} equipment summary, {} pattern rule{}",
        change.by,
        change.file,
        change.added,
        change.changed,
        change.removed,
        a.row,
        a.equipment_summary,
        a.site_rule,
        change
            .provenance
            .as_ref()
            .map_or_else(String::new, |p| format!(
                "; transaction {}, bundle {}, sha256 {}",
                p.transaction, p.bundle, p.digest
            ))
    )
}

/// Existing CSV writer and import approval helper shared with workspace apply.
pub fn serialize(
    session: &kyubi_context::mapping_review::ReviewSession,
    metadata: Option<&kyubi_context::mapping_revision::ExportMetadata>,
) -> Result<kyubi_context::mapping_review::SerializedReview, String> {
    let snapshot = session.snapshot();
    let mapped: Vec<_> = snapshot
        .rows
        .iter()
        .filter(|r| {
            kyubi_context::mapping_rules::MappingStatus::parse(&r.status)
                == Some(kyubi_context::mapping_rules::MappingStatus::Confirmed)
        })
        .cloned()
        .collect();
    let approved = approvals(&mapped, &snapshot.changes, &[]);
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
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_context::names_confirmed::{NamesConfirmed, PartLimits};

    fn change(at: i64) -> MappingChange {
        MappingChange {
            by: ActorId::new("anna").unwrap(),
            at: kyubi_core::TimestampMs::new(at),
            file: "kyubi-web.csv".into(),
            added: 0,
            changed: 3,
            removed: 0,
            approved: ApprovedBy::default(),
            provenance: None,
        }
    }

    #[test]
    fn a_confirmation_whose_change_never_followed_leaves_the_last_change_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let edge = EdgeId::new("edge-1").unwrap();
        append(dir.path(), &edge, change(5)).unwrap();
        // A group of many tags sealed in parts, then the process stopped before its change.
        let tags: Vec<_> = (0..5000)
            .map(|i| ("plc-1".to_owned(), format!("VSD{i}_SPEED")))
            .collect();
        let limits = PartLimits {
            tags_per_part: 2048,
            max_parts: 64,
            text_bytes: 1024,
        };
        let parts = NamesConfirmed::parts(
            "anna",
            9,
            "VSD*_SPEED",
            &"ab".repeat(32),
            &tags,
            None,
            limits,
        );
        assert_eq!(parts.len(), 3);
        // A crash after the second part: recovery still finds the change before them.
        append_records(
            dir.path(),
            &edge,
            vec![
                Record::of(&parts[0]).unwrap(),
                Record::of(&parts[1]).unwrap(),
            ],
        )
        .unwrap();
        assert_eq!(last(dir.path()).unwrap(), Some(change(5)));
        append_records(
            dir.path(),
            &edge,
            parts.iter().map(|p| Record::of(p).unwrap()).collect(),
        )
        .unwrap();
        // Recovery still finds the last change, past the parts.
        assert_eq!(last(dir.path()).unwrap(), Some(change(5)));
        append(dir.path(), &edge, change(10)).unwrap();
        assert_eq!(last(dir.path()).unwrap(), Some(change(10)));
    }
}
