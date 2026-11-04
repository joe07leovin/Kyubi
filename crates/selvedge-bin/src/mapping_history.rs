//! The mapping history: each `mapping import` that stores a mapping appends one record to the
//! edge's hash-chained `<edge>/mapping` log, kept in `mapping-history/` beside the stored mapping
//! (ADR 0009, decision 4). A correction is a new import, never an edit.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, anyhow};
use selvedge_core::mapping_diff::MappingChanges;
use selvedge_core::mapping_prefill::tag_of_address;
use selvedge_core::mapping_rules::RawMappingRow;
use selvedge_core::{
    ActorId, ApprovedBy, EdgeId, Limit, LogId, LogStore as _, MappingChange, Record,
};
use selvedge_mapping_xlsx::{APPROVED_VIA, RuleLine};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};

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
/// first that applies: its machine's Yes on the Equipment summary, a Yes site rule that matches its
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
        .filter(|l| l.status == selvedge_core::mapping_rules::MappingStatus::Confirmed)
        .map(|l| l.rule.contains.to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    let mut approved = ApprovedBy::default();
    for row in mapped {
        if !touched.contains(&(row.device.as_str(), row.address.as_str())) {
            continue;
        }
        let tag = tag_of_address(&row.address).to_lowercase();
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
pub(crate) fn change_of_at(
    by: ActorId,
    file: &Path,
    changes: &MappingChanges,
    approved: ApprovedBy,
    at: selvedge_core::TimestampMs,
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
    std::fs::create_dir_all(dir)
        .with_context(|| format!("cannot create the mapping history folder {}", dir.display()))?;
    let config = WalConfig::builder(
        dir,
        LogId::mapping(edge.clone()),
        LogMode::Sealing,
        Arc::new(NoAlarms),
    )
    .build()
    .map_err(|e| anyhow!("{e}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .context("cannot start the mapping history writer")?;
    runtime.block_on(async {
        let mut wal = WalWriter::<Sealing>::open(config)
            .await
            .with_context(|| format!("cannot open the mapping history at {}", dir.display()))?;
        let sealed = wal.append(vec![Record::MappingChange(change)]).await;
        let closed = wal.close().await;
        sealed.map_err(|e| anyhow!("cannot record the import in the mapping history: {e}"))?;
        closed.map_err(|e| anyhow!("cannot finish the mapping history: {e}"))
    })
}

/// The last import recorded in the history in `dir`, or `None` if no history exists yet. Used to
/// recognise an import whose history record was already sealed, so recovery never seals it twice.
pub fn last(dir: &Path) -> anyhow::Result<Option<MappingChange>> {
    if !dir.exists() {
        return Ok(None);
    }
    let reader = crate::log_view::open(dir)?;
    let page = Limit::new(10_000).map_err(|e| anyhow!("{e}"))?;
    let mut since = None;
    let mut last = None;
    loop {
        let rows = reader
            .rows_since_blocking(since, page)
            .map_err(|e| anyhow!("cannot read the mapping history at {}: {e}", dir.display()))?;
        let Some(tail) = rows.last() else { break };
        last = match tail.record() {
            Record::MappingChange(change) => Some(change.clone()),
            other => {
                return Err(anyhow!(
                    "the mapping history at {} holds an unexpected record: {other:?}",
                    dir.display()
                ));
            }
        };
        if rows.len() < page.get() as usize {
            break;
        }
        since = Some(tail.id());
    }
    Ok(last)
}

/// One line of the history, for people.
pub fn describe(change: &MappingChange) -> String {
    let a = &change.approved;
    format!(
        "mapping import by {} of {}: {} added, {} changed, {} removed; approved by {} row, {} equipment summary, {} site rule{}",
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
