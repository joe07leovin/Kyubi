//! Review session for mapping rows (ADR 0019, step 1). Pure: no I/O, no async, no terminal types.
//!
//! [`ReviewSession`] holds the rows, their answers, the pending edits, and the suggestion with
//! reason and confidence. [`ReviewFilter`] selects rows by status, confidence, equipment class,
//! declared cells, or text search. [`bulk_answer`] applies an answer to every row that matches a filter,
//! recording the approval category. [`ReviewSession::diff`] computes the changes a confirm would apply,
//! reusing [`diff_mappings`](crate::mapping_diff::diff_mappings).

use crate::mapping_confidence::Confidence;
use crate::mapping_diff::{self, MappingChanges};
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::MappingSchema;

/// Existing workbook reason identifying an equipment-summary approval.
/// Shared by review projection and the workbook adapter; not a new column.
pub const EQUIPMENT_SUMMARY_APPROVAL: &str = "approved via equipment summary";

/// A single, materialized review projection. Answers are written into status
/// before its mapped count and diff are calculated.
#[derive(Debug, Clone)]
pub struct ReviewSnapshot {
    /// Every row, including No and Not sure, with current answers applied.
    pub rows: Vec<RawMappingRow>,
    /// Number of confirmed rows in `rows`.
    pub mapped: usize,
    /// Changes computed from exactly these materialized rows.
    pub changes: MappingChanges,
}

/// One serialization result supplied by the composition root's existing CSV
/// writer. Stored bytes, the provenance-bearing draft and audit summary all
/// come from the same immutable session projection.
pub struct SerializedReview {
    /// Canonical stored mapping bytes, without export provenance.
    pub mapping: Vec<u8>,
    /// Draft-file bytes, preserving export provenance when present.
    pub draft: Vec<u8>,
    /// Confirmed row count from the materialized projection.
    pub mapped: usize,
    /// Diff from the same rows serialized above.
    pub changes: MappingChanges,
    /// Approval counts calculated with the same helper used by mapping import.
    pub approved: kyubi_context_contract::context_audit::ApprovedBy,
}

impl SerializedReview {
    /// Builds the audit event without independently recounting session state.
    pub fn change(
        &self,
        by: crate::ActorId,
        at: crate::TimestampMs,
        file: String,
    ) -> kyubi_context_contract::context_audit::MappingChange {
        let count = |n| u32::try_from(n).unwrap_or(u32::MAX);
        kyubi_context_contract::context_audit::MappingChange {
            by,
            at,
            file,
            added: count(self.changes.added.len()),
            changed: count(self.changes.changed.len()),
            removed: count(self.changes.removed.len()),
            approved: self.approved,
            provenance: None,
        }
    }
}

/// How a Yes answer was approved, for the history record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalCategory {
    /// The engineer answered Yes on this tag's own row.
    Row,
    /// A bulk answer filtered by equipment approved it (matches Equipment summary sheet).
    EquipmentSummary,
    /// A bulk answer filtered by something other than equipment approved it.
    BulkFilter,
}

/// One row in a review session: the mapping row, its current answer, and its approval category.
#[derive(Debug, Clone)]
pub struct ReviewRow {
    /// The mapping row.
    pub row: RawMappingRow,
    /// The answer the engineer has given, if any. `None` when not yet reviewed.
    pub answer: Option<MappingStatus>,
    /// How this Yes was approved; `None` when no Yes answer, or answered No/not yet.
    pub approval: Option<ApprovalCategory>,
}

impl ReviewRow {
    /// Current answer, falling back to the draft status.
    pub fn status(&self) -> MappingStatus {
        self.answer.unwrap_or_else(|| {
            MappingStatus::parse(&self.row.status).unwrap_or(MappingStatus::Suggested)
        })
    }
}

/// Whole-session review totals, independent of the active UI filter.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReviewCounts {
    /// Rows currently answered Yes.
    pub yes: usize,
    /// Rows currently answered No.
    pub no: usize,
    /// Rows currently Not sure.
    pub not_sure: usize,
    /// Rows answered or changed since this session opened.
    pub edited: usize,
}

/// A review filter: each field narrows the set of rows; all must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewFilter {
    /// Filter by current review status.
    pub status: Option<MappingStatus>,
    /// Filter by confidence level.
    pub confidence: Option<Confidence>,
    /// Filter by equipment class (case-insensitive exact match).
    pub equipment_class: Option<String>,
    /// Pack-named cell filters (case-insensitive exact matches).
    pub cells: std::collections::BTreeMap<String, String>,
    /// Free text search: matches every retained cell
    /// (case-insensitive substring).
    pub text: Option<String>,
}

impl ReviewFilter {
    /// Whether `row` in the session matches every active field of this filter.
    pub fn matches(&self, entry: &ReviewRow) -> bool {
        if let Some(status) = self.status {
            let effective = entry.answer.unwrap_or_else(|| {
                MappingStatus::parse(&entry.row.status).unwrap_or(MappingStatus::Suggested)
            });
            if effective != status {
                return false;
            }
        }
        if let Some(confidence) = self.confidence {
            let row_conf = Confidence::parse(&entry.row.confidence);
            if row_conf != Some(confidence) {
                return false;
            }
        }
        if let Some(ref class) = self.equipment_class
            && !entry.row.equipment_class.eq_ignore_ascii_case(class)
        {
            return false;
        }
        if self
            .cells
            .iter()
            .any(|(name, value)| !entry.row.cell(name).eq_ignore_ascii_case(value))
        {
            return false;
        }
        if let Some(ref text) = self.text {
            let needle = text.as_bytes();
            if needle.is_empty() {
                return true;
            }
            let mut haystack = entry.row.values();
            if !haystack.any(|field| {
                field
                    .as_bytes()
                    .windows(needle.len())
                    .any(|part| part.eq_ignore_ascii_case(needle))
            }) {
                return false;
            }
        }
        true
    }

    /// Whether this filter selects rows by equipment class (and nothing else that would make it
    /// a general filter).
    fn is_equipment_only(&self) -> bool {
        self.equipment_class.is_some()
            && self.status.is_none()
            && self.confidence.is_none()
            && self.cells.is_empty()
            && self.text.is_none()
    }
}

/// The review session: holds every row and its answer.
#[derive(Debug, Clone)]
pub struct ReviewSession {
    entries: Vec<ReviewRow>,
    original_rows: Vec<RawMappingRow>,
    schema: MappingSchema,
    /// The mapped rows of the stored mapping, for diffing on confirm.
    stored_rows: Vec<RawMappingRow>,
}

impl ReviewSession {
    /// Captured schema used for canonical serialization and activation checks.
    pub fn schema(&self) -> &MappingSchema {
        &self.schema
    }

    /// Creates a session from the draft's rows and the stored mapping's mapped rows. The stored
    /// rows are the Yes rows currently in the stored mapping (before this review); they are used
    /// to compute the diff on confirm.
    pub fn new(
        draft_rows: Vec<RawMappingRow>,
        stored_rows: Vec<RawMappingRow>,
        schema: MappingSchema,
    ) -> Self {
        let original_rows = draft_rows.clone();
        let entries = draft_rows
            .into_iter()
            .map(|row| ReviewRow {
                row,
                answer: None,
                approval: None,
            })
            .collect();
        Self {
            entries,
            original_rows,
            schema,
            stored_rows,
        }
    }

    /// Opening mapped rows, retained across discovery refresh and draft reopen.
    pub fn stored_rows(&self) -> &[RawMappingRow] {
        &self.stored_rows
    }

    /// All entries.
    pub fn entries(&self) -> &[ReviewRow] {
        &self.entries
    }

    /// Whether a row was answered or its cells changed during this session.
    /// Direct adapter field edits are observed without changing review decisions.
    pub fn is_edited(&self, index: usize) -> bool {
        self.entries
            .get(index)
            .zip(self.original_rows.get(index))
            .is_some_and(|(entry, original)| entry.answer.is_some() || entry.row != *original)
    }

    /// Status counts and distinct edited rows across the complete session.
    pub fn counts(&self) -> ReviewCounts {
        let mut counts = ReviewCounts::default();
        for (index, entry) in self.entries.iter().enumerate() {
            match entry.status() {
                MappingStatus::Confirmed => counts.yes += 1,
                MappingStatus::Ignore => counts.no += 1,
                MappingStatus::Suggested => counts.not_sure += 1,
            }
            counts.edited += usize::from(self.is_edited(index));
        }
        counts
    }

    /// Mutable access to all entries.
    pub fn entries_mut(&mut self) -> &mut [ReviewRow] {
        &mut self.entries
    }

    /// The entries that match the filter, as `(index, &entry)`.
    pub fn filtered(&self, filter: &ReviewFilter) -> Vec<(usize, &ReviewRow)> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| filter.matches(entry))
            .collect()
    }

    /// Answers the row at `index` with `status`. Records the approval category as [`Row`].
    ///
    /// [`Row`]: ApprovalCategory::Row
    pub fn answer(&mut self, index: usize, status: MappingStatus) {
        if let Some(entry) = self.entries.get_mut(index) {
            entry.answer = Some(status);
            entry.approval = if status == MappingStatus::Confirmed {
                Some(ApprovalCategory::Row)
            } else {
                None
            };
        }
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the session has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The diff that a confirm would apply: the Yes rows of this session against the stored
    /// mapping's rows. Reuses [`diff_mappings`](crate::mapping_diff::diff_mappings).
    pub fn diff(&self) -> MappingChanges {
        self.snapshot().changes
    }

    /// Materializes every current answer once, using the storage status
    /// vocabulary. Neither saving nor applying may clone unprojected rows.
    pub fn snapshot(&self) -> ReviewSnapshot {
        let rows: Vec<_> = self
            .entries
            .iter()
            .map(|entry| {
                let mut row = entry.row.clone();
                if let Some(answer) = entry.answer {
                    row.status = answer.as_str().to_owned();
                    if answer == MappingStatus::Confirmed {
                        crate::source_names::reviewed(&mut row);
                        match entry.approval {
                            Some(ApprovalCategory::EquipmentSummary) => {
                                row.reason = EQUIPMENT_SUMMARY_APPROVAL.to_owned()
                            }
                            // An explicit row or general-filter decision supersedes
                            // an old equipment-summary marker. BulkFilter remains
                            // its own session category; the existing ledger uses
                            // the manual row bucket (ADR 0019 decision 9).
                            _ if row.reason == EQUIPMENT_SUMMARY_APPROVAL => row.reason.clear(),
                            _ => {}
                        }
                    }
                }
                row
            })
            .collect();
        let yes: Vec<_> = rows
            .iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .cloned()
            .collect();
        ReviewSnapshot {
            mapped: yes.len(),
            changes: mapping_diff::diff_mappings(&self.schema, &self.stored_rows, &yes),
            rows,
        }
    }
}

/// Applies `status` to every row in the session that matches `filter`, recording the approval
/// category: [`EquipmentSummary`] when the filter is by equipment class only, otherwise
/// [`BulkFilter`]. Returns how many rows were changed.
///
/// [`EquipmentSummary`]: ApprovalCategory::EquipmentSummary
/// [`BulkFilter`]: ApprovalCategory::BulkFilter
pub fn bulk_answer(
    session: &mut ReviewSession,
    filter: &ReviewFilter,
    status: MappingStatus,
) -> usize {
    let category = if filter.is_equipment_only() {
        ApprovalCategory::EquipmentSummary
    } else {
        ApprovalCategory::BulkFilter
    };
    let indices: Vec<usize> = session
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| filter.matches(entry))
        .map(|(i, _)| i)
        .collect();
    let mut changed = 0;
    for i in indices {
        let entry = &mut session.entries[i];
        entry.answer = Some(status);
        entry.approval = if status == MappingStatus::Confirmed {
            Some(category)
        } else {
            None
        };
        changed += 1;
    }
    changed
}

/// Counts the approval categories of all Yes rows in the session, as `(row, equipment_summary,
/// bulk_filter)`.
pub fn approval_counts(session: &ReviewSession) -> (u32, u32, u32) {
    let mut row = 0u32;
    let mut equipment = 0u32;
    let mut bulk = 0u32;
    for entry in &session.entries {
        if entry.answer == Some(MappingStatus::Confirmed) {
            match entry.approval {
                Some(ApprovalCategory::Row) => row += 1,
                Some(ApprovalCategory::EquipmentSummary) => equipment += 1,
                Some(ApprovalCategory::BulkFilter) => bulk += 1,
                None => row += 1,
            }
        }
    }
    (row, equipment, bulk)
}

impl Confidence {
    /// Parses a confidence string; `None` for anything unrecognised.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "High" => Some(Self::High),
            "Medium" => Some(Self::Medium),
            "Low" => Some(Self::Low),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_materializes_answers_and_edits_before_diff() {
        let row = RawMappingRow {
            device: "demo".into(),
            address: "i=1".into(),
            status: "suggested".into(),
            ..Default::default()
        };
        let mut session = ReviewSession::new(vec![row], vec![], crate::test_schema::schema());
        session.answer(0, MappingStatus::Confirmed);
        session.entries_mut()[0]
            .row
            .set_cell("area", "mixing".into());
        session.entries_mut()[0].row.set_cell("unit", "u300".into());
        let snapshot = session.snapshot();
        assert_eq!(snapshot.mapped, 1);
        assert_eq!(snapshot.rows[0].status, "confirmed");
        assert_eq!(snapshot.rows[0].cell("area"), "mixing");
        assert_eq!(snapshot.rows[0].cell("unit"), "u300");
        assert_eq!(snapshot.changes.added.len(), 1);
        assert_eq!(session.entries()[0].row.status, "suggested");
        session.answer(0, MappingStatus::Ignore);
        assert_eq!(session.snapshot().rows[0].status, "ignore");
        assert_eq!(session.snapshot().mapped, 0);
    }

    struct R {
        n: usize,
        addr: &'static str,
        status: &'static str,
        conf: &'static str,
        class: &'static str,
        area: &'static str,
        eq: &'static str,
        sig: &'static str,
    }

    fn build(r: R) -> RawMappingRow {
        RawMappingRow {
            row: r.n,
            device: "plc".into(),
            address: format!("nsu=x;s={}", r.addr),
            status: r.status.into(),
            confidence: r.conf.into(),
            equipment_class: r.class.into(),
            equipment: r.eq.into(),
            signal: r.sig.into(),
            ..RawMappingRow::default()
        }
        .with_cells([
            ("area", r.area.into()),
            ("site", "pbg".into()),
            ("unit", "u200".into()),
        ])
    }

    fn sample_rows() -> Vec<RawMappingRow> {
        vec![
            build(R {
                n: 2,
                addr: "TK201.Level",
                status: "suggested",
                conf: "High",
                class: "tank",
                area: "salts",
                eq: "tk-201",
                sig: "level",
            }),
            build(R {
                n: 3,
                addr: "TK201.Temp",
                status: "suggested",
                conf: "Medium",
                class: "tank",
                area: "salts",
                eq: "tk-201",
                sig: "temp",
            }),
            build(R {
                n: 4,
                addr: "P101.Speed",
                status: "confirmed",
                conf: "High",
                class: "pump",
                area: "mixing",
                eq: "p-101",
                sig: "speed",
            }),
            build(R {
                n: 5,
                addr: "R301.Level",
                status: "suggested",
                conf: "Low",
                class: "reactor",
                area: "salts",
                eq: "r-301",
                sig: "level",
            }),
            build(R {
                n: 6,
                addr: "AG42.Speed",
                status: "ignore",
                conf: "Medium",
                class: "agitator",
                area: "mixing",
                eq: "ag-42",
                sig: "speed",
            }),
        ]
    }

    fn session(draft: Vec<RawMappingRow>, stored: Vec<RawMappingRow>) -> ReviewSession {
        ReviewSession::new(draft, stored, crate::test_schema::schema())
    }

    // --- filter by status ---

    #[test]
    fn filter_by_suggested_status() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Suggested),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 3);
        assert!(matched.iter().all(|(_, e)| e.row.status == "suggested"));
    }

    #[test]
    fn filter_by_confirmed_status() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Confirmed),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.address, "nsu=x;s=P101.Speed");
    }

    #[test]
    fn filter_by_ignore_status() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Ignore),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.equipment, "ag-42");
    }

    // --- filter by confidence ---

    #[test]
    fn filter_by_high_confidence() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            confidence: Some(Confidence::High),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2);
    }

    #[test]
    fn filter_by_low_confidence() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            confidence: Some(Confidence::Low),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.equipment_class, "reactor");
    }

    // --- filter by equipment class ---

    #[test]
    fn filter_by_equipment_class() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2);
        assert!(matched.iter().all(|(_, e)| e.row.equipment_class == "tank"));
    }

    #[test]
    fn filter_by_equipment_class_case_insensitive() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("TANK".into()),
            ..Default::default()
        };
        assert_eq!(s.filtered(&filter).len(), 2);
    }

    // --- filter by area ---

    #[test]
    fn filter_by_area() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            cells: std::collections::BTreeMap::from([("area".into(), "mixing".into())]),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2);
        assert!(
            matched
                .iter()
                .all(|(_, e)| e.row.cell("area").eq_ignore_ascii_case("mixing"))
        );
    }

    // --- text search ---

    #[test]
    fn text_search_matches_device() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("plc".into()),
            ..Default::default()
        };
        assert_eq!(s.filtered(&filter).len(), 5);
    }

    #[test]
    fn text_search_matches_address_substring() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("TK201".into()),
            ..Default::default()
        };
        assert_eq!(s.filtered(&filter).len(), 2);
    }

    #[test]
    fn text_search_matches_equipment_name() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("r-301".into()),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.equipment_class, "reactor");
    }

    #[test]
    fn text_search_is_case_insensitive() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("LEVEL".into()),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2);
    }

    #[test]
    fn text_search_no_match() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("zzz_not_here".into()),
            ..Default::default()
        };
        assert!(s.filtered(&filter).is_empty());
    }

    // --- combined filters ---

    #[test]
    fn combined_status_and_confidence() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Suggested),
            confidence: Some(Confidence::High),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.address, "nsu=x;s=TK201.Level");
    }

    #[test]
    fn combined_area_and_equipment_class() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            cells: std::collections::BTreeMap::from([("area".into(), "salts".into())]),
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2);
    }

    #[test]
    fn combined_text_and_confidence() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("speed".into()),
            confidence: Some(Confidence::High),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.equipment, "p-101");
    }

    #[test]
    fn all_filters_combined() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Suggested),
            confidence: Some(Confidence::High),
            equipment_class: Some("tank".into()),
            cells: std::collections::BTreeMap::from([("area".into(), "salts".into())]),
            text: Some("level".into()),
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.row.address, "nsu=x;s=TK201.Level");
    }

    #[test]
    fn contradicting_filters_match_nothing() {
        let s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Confirmed),
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        assert!(s.filtered(&filter).is_empty());
    }

    // --- answer ---

    #[test]
    fn answer_sets_status_and_approval() {
        let mut s = session(sample_rows(), vec![]);
        s.answer(0, MappingStatus::Confirmed);
        assert_eq!(s.entries[0].answer, Some(MappingStatus::Confirmed));
        assert_eq!(s.entries[0].approval, Some(ApprovalCategory::Row));
    }

    #[test]
    fn answer_no_clears_approval() {
        let mut s = session(sample_rows(), vec![]);
        s.answer(0, MappingStatus::Confirmed);
        s.answer(0, MappingStatus::Ignore);
        assert_eq!(s.entries[0].answer, Some(MappingStatus::Ignore));
        assert_eq!(s.entries[0].approval, None);
    }

    #[test]
    fn answered_yes_changes_effective_status_for_filter() {
        let mut s = session(sample_rows(), vec![]);
        s.answer(0, MappingStatus::Confirmed);
        let filter = ReviewFilter {
            status: Some(MappingStatus::Confirmed),
            ..Default::default()
        };
        let matched = s.filtered(&filter);
        assert_eq!(matched.len(), 2, "original confirmed + newly answered");
    }

    // --- bulk answer ---

    #[test]
    fn bulk_answer_by_equipment_class_records_equipment_summary() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        let changed = bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        assert_eq!(changed, 2);
        for (i, entry) in s.entries().iter().enumerate() {
            if entry.row.equipment_class == "tank" {
                assert_eq!(entry.answer, Some(MappingStatus::Confirmed), "row {i}");
                assert_eq!(
                    entry.approval,
                    Some(ApprovalCategory::EquipmentSummary),
                    "row {i}"
                );
            }
        }
    }

    #[test]
    fn bulk_answer_by_area_records_bulk_filter() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            cells: std::collections::BTreeMap::from([("area".into(), "mixing".into())]),
            ..Default::default()
        };
        let changed = bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        assert_eq!(changed, 2);
        for entry in s.entries() {
            if entry.row.cell("area").eq_ignore_ascii_case("mixing") {
                assert_eq!(entry.approval, Some(ApprovalCategory::BulkFilter));
            }
        }
    }

    #[test]
    fn bulk_answer_by_text_search_records_bulk_filter() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            text: Some("speed".into()),
            ..Default::default()
        };
        let changed = bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        assert_eq!(changed, 2);
        for entry in s.entries() {
            if entry.answer == Some(MappingStatus::Confirmed) && entry.row.signal == "speed" {
                assert_eq!(entry.approval, Some(ApprovalCategory::BulkFilter));
            }
        }
    }

    #[test]
    fn bulk_answer_does_not_touch_rows_outside_filter() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        for entry in s.entries() {
            if entry.row.equipment_class != "tank" {
                assert_eq!(
                    entry.answer, None,
                    "non-tank row {} should not be touched",
                    entry.row.address
                );
                assert_eq!(entry.approval, None);
            }
        }
    }

    #[test]
    fn bulk_no_clears_approval_for_affected_rows() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("tank".into()),
            ..Default::default()
        };
        bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        bulk_answer(&mut s, &filter, MappingStatus::Ignore);
        for entry in s.entries() {
            if entry.row.equipment_class == "tank" {
                assert_eq!(entry.answer, Some(MappingStatus::Ignore));
                assert_eq!(entry.approval, None);
            }
        }
    }

    #[test]
    fn bulk_with_equipment_plus_another_field_is_bulk_filter_not_equipment_summary() {
        let mut s = session(sample_rows(), vec![]);
        let filter = ReviewFilter {
            equipment_class: Some("tank".into()),
            confidence: Some(Confidence::High),
            ..Default::default()
        };
        let changed = bulk_answer(&mut s, &filter, MappingStatus::Confirmed);
        assert_eq!(changed, 1, "only the High-confidence tank");
        assert_eq!(
            s.entries[0].approval,
            Some(ApprovalCategory::BulkFilter),
            "equipment_class + confidence = bulk_filter, not equipment_summary"
        );
    }

    // --- approval counts ---

    #[test]
    fn approval_counts_reflect_answer_categories() {
        let mut s = session(sample_rows(), vec![]);
        s.answer(0, MappingStatus::Confirmed);
        let eq_filter = ReviewFilter {
            equipment_class: Some("pump".into()),
            ..Default::default()
        };
        bulk_answer(&mut s, &eq_filter, MappingStatus::Confirmed);
        let area_filter = ReviewFilter {
            cells: std::collections::BTreeMap::from([("area".into(), "salts".into())]),
            confidence: Some(Confidence::Low),
            ..Default::default()
        };
        bulk_answer(&mut s, &area_filter, MappingStatus::Confirmed);
        let (row, equipment, bulk) = approval_counts(&s);
        assert_eq!(row, 1, "the individual answer");
        assert_eq!(equipment, 1, "the pump via equipment filter");
        assert_eq!(bulk, 1, "the reactor via area+confidence filter");
    }

    // --- diff against stored mapping ---

    #[test]
    fn diff_shows_added_tags_when_stored_is_empty() {
        let draft = sample_rows();
        let mut s = session(draft, vec![]);
        s.answer(0, MappingStatus::Confirmed);
        let diff = s.diff();
        assert_eq!(
            diff.added.len(),
            2,
            "newly confirmed + originally confirmed"
        );
        assert!(diff.changed.is_empty());
        assert!(diff.removed.is_empty());
    }

    #[test]
    fn diff_matches_import_path_for_same_input() {
        let stored = vec![build(R {
            n: 2,
            addr: "TK201.Level",
            status: "confirmed",
            conf: "High",
            class: "tank",
            area: "salts",
            eq: "tk-201",
            sig: "level",
        })];
        let mut draft = sample_rows();
        draft[0].signal = "tank-level".into();
        let mut s = session(draft.clone(), stored.clone());
        s.answer(0, MappingStatus::Confirmed);
        let review_diff = s.diff();

        let import_yes: Vec<RawMappingRow> = draft
            .into_iter()
            .enumerate()
            .filter(|(i, _)| {
                *i == 0
                    || MappingStatus::parse(&sample_rows()[*i].status)
                        == Some(MappingStatus::Confirmed)
            })
            .map(|(_, r)| r)
            .collect();
        let import_diff =
            mapping_diff::diff_mappings(&crate::test_schema::schema(), &stored, &import_yes);

        assert_eq!(
            review_diff.changed.len(),
            import_diff.changed.len(),
            "same number of changes"
        );
        assert_eq!(
            review_diff.changed[0].fields.len(),
            import_diff.changed[0].fields.len(),
            "same fields changed"
        );
        for (r, i) in review_diff.changed[0]
            .fields
            .iter()
            .zip(&import_diff.changed[0].fields)
        {
            assert_eq!(r.header, i.header);
            assert_eq!(r.before, i.before);
            assert_eq!(r.after, i.after);
        }
    }

    #[test]
    fn diff_shows_removed_when_stored_tag_is_not_yes() {
        let stored = vec![build(R {
            n: 2,
            addr: "TK201.Level",
            status: "confirmed",
            conf: "High",
            class: "tank",
            area: "salts",
            eq: "tk-201",
            sig: "level",
        })];
        let s = session(sample_rows(), stored);
        let diff = s.diff();
        assert_eq!(
            diff.removed.len(),
            1,
            "stored tag not answered Yes is removed"
        );
        assert_eq!(diff.removed[0].tag.address, "nsu=x;s=TK201.Level");
    }

    // --- 5,000-row session: filter performance ---

    #[test]
    fn five_thousand_rows_filter_under_budget() {
        let classes = ["tank", "pump", "reactor", "valve", "agitator"];
        let areas = ["salts", "mixing", "drying", "packing", "utilities"];
        let confidences = ["High", "Medium", "Low"];
        let statuses = ["suggested", "confirmed", "ignore"];

        let rows: Vec<RawMappingRow> = (0..5000)
            .map(|i| {
                RawMappingRow {
                    row: i + 2,
                    device: "plc".into(),
                    address: format!("nsu=x;s=Tag{i}"),
                    status: statuses[i % statuses.len()].into(),
                    confidence: confidences[i % confidences.len()].into(),
                    equipment_class: classes[i % classes.len()].into(),
                    equipment: format!("eq-{i}"),
                    signal: format!("sig-{i}"),
                    ..RawMappingRow::default()
                }
                .with_cells([
                    ("area", areas[i % areas.len()].into()),
                    ("site", "pbg".into()),
                    ("unit", "u200".into()),
                ])
            })
            .collect();

        let s = session(rows, vec![]);

        let start = std::time::Instant::now();

        let f1 = ReviewFilter {
            status: Some(MappingStatus::Suggested),
            confidence: Some(Confidence::High),
            ..Default::default()
        };
        let _ = s.filtered(&f1);

        let f2 = ReviewFilter {
            equipment_class: Some("tank".into()),
            cells: std::collections::BTreeMap::from([("area".into(), "salts".into())]),
            ..Default::default()
        };
        let _ = s.filtered(&f2);

        let f3 = ReviewFilter {
            text: Some("Tag42".into()),
            ..Default::default()
        };
        let _ = s.filtered(&f3);

        let f4 = ReviewFilter {
            status: Some(MappingStatus::Confirmed),
            confidence: Some(Confidence::Medium),
            equipment_class: Some("pump".into()),
            cells: std::collections::BTreeMap::from([("area".into(), "mixing".into())]),
            text: Some("sig".into()),
        };
        let _ = s.filtered(&f4);

        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 100,
            "4 filters on 5,000 rows took {elapsed:?}, budget is 100 ms"
        );
    }
    #[test]
    fn counts_follow_answers_bulk_and_direct_edits_without_changing_review() {
        let rows = vec![
            RawMappingRow {
                status: "confirmed".into(),
                ..RawMappingRow::default()
            },
            RawMappingRow {
                status: "ignore".into(),
                ..RawMappingRow::default()
            },
            RawMappingRow {
                status: "suggested".into(),
                ..RawMappingRow::default()
            },
            RawMappingRow::default(),
        ];
        let mut s = session(rows, vec![]);
        assert_eq!(
            s.counts(),
            ReviewCounts {
                yes: 1,
                no: 1,
                not_sure: 2,
                edited: 0
            }
        );
        s.answer(2, MappingStatus::Confirmed);
        s.entries_mut()[1].row.signal = "temperature".into();
        assert_eq!(
            s.counts(),
            ReviewCounts {
                yes: 2,
                no: 1,
                not_sure: 1,
                edited: 2
            }
        );
        s.answer(2, MappingStatus::Ignore);
        assert_eq!(s.counts().edited, 2);
        bulk_answer(&mut s, &ReviewFilter::default(), MappingStatus::Confirmed);
        assert_eq!(
            s.counts(),
            ReviewCounts {
                yes: 4,
                no: 0,
                not_sure: 0,
                edited: 4
            }
        );
        assert!(!s.is_edited(99));
    }
}
