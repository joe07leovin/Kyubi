//! What a mapping workbook holds, apart from how a file format lays it out.
//!
//! The base program reads and writes these through the [`crate::ports::WorkbookFormat`] port;
//! a format package (the Excel one, say) fills them from its own file.

use crate::mapping_ontology::Unit;
use crate::mapping_prefill::{RuleProposal, SiteRule};
use crate::mapping_revision::ExportMetadata;
use crate::mapping_rules::{MappingStatus, RawMappingRow};

/// One ontology term, for the Allowed-words sheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowedTerm {
    /// The value written in the cell.
    pub name: String,
    /// One line on what it means.
    pub description: String,
    /// A broader term of the same list; empty if none.
    pub parent: String,
}

/// The lists behind the drop-downs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowedValues {
    /// ONT-001 equipment classes.
    pub equipment_classes: Vec<AllowedTerm>,
    /// ONT-001 signal properties.
    pub signal_properties: Vec<AllowedTerm>,
    /// The units table: shown as people write a unit, stored as its code. It is written to the
    /// Allowed-words sheet, and a workbook is read back with the table it carries.
    pub units: Vec<Unit>,
}

/// One line of the Naming rules sheet: a rule and whether the engineer said to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLine {
    /// The rule.
    pub rule: SiteRule,
    /// `Confirmed` (Yes) rules are applied by the next export; `Suggested` (Not sure) ones, such as
    /// a proposal, are kept but not applied; `Ignore` (No) ones are kept for the record.
    pub status: MappingStatus,
    /// Why the line is there, for people (a proposal says how many corrections follow it). Not read
    /// back.
    pub note: String,
}

impl RuleLine {
    /// A proposal made from the engineers' corrections, waiting for a Yes.
    pub fn proposed(proposal: &RuleProposal) -> Self {
        Self {
            rule: proposal.rule.clone(),
            status: MappingStatus::Suggested,
            note: format!(
                "Proposed: {} corrected rows follow this pattern. Say Yes to use it.",
                proposal.rows
            ),
        }
    }
}

/// What a workbook holds: the tag rows and the naming rules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkbookData {
    /// Versioned collection intent/context; absent in legacy files.
    pub workspace: Option<WorkspaceBook>,
    /// Export base and capture time; absent in older workbooks.
    pub export: Option<ExportMetadata>,
    /// One row per PLC tag.
    pub rows: Vec<RawMappingRow>,
    /// The Naming rules sheet.
    pub rules: Vec<RuleLine>,
    /// What the Tags sheet's top line says about where the workbook is from.
    pub info: SheetInfo,
    /// What the Equipment summary's answers did to the rows; filled in by reading only.
    pub bulk: EquipmentAnswers,
}

/// Where a workbook is from, for the top line of the Tags sheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetInfo {
    /// Explicit values keyed by declared field name; absent values come from the rows.
    pub cells: std::collections::BTreeMap<String, String>,
    /// The device; empty takes it from the rows.
    pub device: String,
    /// When the workbook was exported, as the text to show; empty leaves it out.
    pub exported_at: String,
}

/// What the Equipment summary's answers did to the rows: for the import report.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EquipmentAnswers {
    /// Signals set to Yes by a Yes on their machine.
    pub approved: usize,
    /// Signals set to No by a No on their machine.
    pub declined: usize,
    /// Signals a Yes did not approve because the export suggested No for them.
    pub held_back: usize,
    /// Signals of an answered machine that already had their own answer, which stays.
    pub answered: usize,
    /// Machines answered Yes or No that have no signal on the Tags sheet.
    pub unmatched: Vec<String>,
}

/// One independent collection decision, keyed by immutable source identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionChoice {
    /// Configured connection ID.
    pub device: String,
    /// Canonical source address.
    pub address: String,
    /// Collect this source; unrelated to mapping Yes/No.
    pub enabled: bool,
}
/// Workspace context carried beside the existing mapping workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBook {
    /// Opening collection/configuration digest.
    pub collection_base: String,
    /// Exact retained draft digest at export, preventing Excel/TUI lost updates.
    pub draft_digest: String,
    /// Opaque composition context, chunked across cells without truncation.
    pub context: String,
    /// Explicit visible choices; never inferred from mapping approval.
    pub collection: Vec<CollectionChoice>,
}
