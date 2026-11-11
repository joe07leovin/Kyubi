//! Shared workspace foundation (ADR 0020). Discovery, collection and mapping are
//! independent. No network, file writes, terminal state or runtime activation.

use std::collections::{BTreeMap, BTreeSet};

use crate::mapping_asset::AssetKey;
use crate::mapping_review::{ApprovalCategory, ReviewFilter, ReviewSession, ReviewSnapshot};
use crate::mapping_revision::ExportMetadata;
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::{ChannelAddress, DeviceId, MappingProblem, SourceChannel};

/// Stable mapping identity; display order and row numbers are never identities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SignalKey {
    /// Configured connection identifier.
    pub device: DeviceId,
    /// Canonical source address, including namespace URI for source.
    pub address: ChannelAddress,
}

impl SignalKey {
    /// Identifies a source channel using the existing mapping key vocabulary.
    pub fn of(channel: &SourceChannel) -> Self {
        Self {
            device: channel.device.clone(),
            address: channel.address.clone(),
        }
    }

    /// Identifies a mapping row without relying on display order.
    pub fn of_row(row: &RawMappingRow) -> Result<Self, WorkspaceError> {
        Ok(Self {
            device: DeviceId::new(row.device.clone())
                .map_err(|_| WorkspaceError::InvalidIdentity)?,
            address: ChannelAddress::new(row.address.clone())
                .map_err(|_| WorkspaceError::InvalidIdentity)?,
        })
    }
}

/// Both bases must be checked under the eventual revision transaction's lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBase {
    /// Existing mapping export provenance, preserved for CSV/Excel interchange.
    pub mapping: ExportMetadata,
    /// SHA-256 of collection configuration bytes, or `none` before first apply.
    pub collection_digest: String,
}

impl WorkspaceBase {
    /// Validates metadata; malformed bases must never become unprotected edits.
    pub fn validate(&self) -> Result<(), WorkspaceError> {
        self.mapping
            .validate()
            .map_err(|_| WorkspaceError::InvalidBase)?;
        ExportMetadata {
            base_digest: self.collection_digest.clone(),
            captured_at: self.mapping.captured_at.clone(),
        }
        .validate()
        .map_err(|_| WorkspaceError::InvalidBase)
    }
}

/// A named semantic field declared by the captured schema.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowField {
    name: String,
    label: String,
}
impl RowField {
    /// A display descriptor; mutation still checks permission against the captured schema.
    pub fn new(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
        }
    }
    /// Stable column name supplied by the pack.
    pub fn column(&self) -> &str {
        &self.name
    }
    /// Operator label supplied by the pack.
    pub fn label(&self) -> &str {
        &self.label
    }
}
/// Shared edit descriptors use exactly the same field contract as individual edits.
pub type SharedField = RowField;

/// Collection preview, independent of the mapped-row diff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionChanges {
    /// Channels that will start collection after explicit activation/restart.
    pub enabled: Vec<SourceChannel>,
    /// Channels that will stop collection after explicit activation/restart.
    pub disabled: Vec<SourceChannel>,
}

/// One immutable candidate for adapter validation, serialization and commit.
/// Constructing this value does not save or activate anything.
pub struct WorkspaceRevision {
    /// Original bases; a storage adapter must compare both before activation.
    pub base: WorkspaceBase,
    /// Materialized answers and mapping diff from the existing review model.
    pub mapping: ReviewSnapshot,
    /// Full desired collection set, including unresolved/unmapped signals.
    pub collection: Vec<SourceChannel>,
    /// Collection changes from the opening configuration.
    pub collection_changes: CollectionChanges,
    /// Mapped AND collected channels, eligible under mapped-only publication.
    pub publishable: Vec<SourceChannel>,
}

/// Errors prevent partial in-memory operations and invalid revision proposals.
#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    /// Only pack-declared semantic fields may be edited.
    #[error("field is not editable in the active schema: {0}")]
    InvalidField(String),
    /// Missing device or address.
    #[error("a workspace row needs a device and source address")]
    InvalidIdentity,
    /// Missing or malformed provenance.
    #[error("invalid workspace base; refresh mapping and collection configuration")]
    InvalidBase,
    /// Conflicting source definitions or repeated mapping rows.
    #[error("duplicate or conflicting source: {0:?}")]
    DuplicateSource(SignalKey),
    /// A row refers to no known discovered or configured source.
    #[error("source is not in the workspace catalog: {0:?}")]
    UnknownSource(SignalKey),
    /// Existing shared mapping validation rejected the proposed meaning.
    #[error("workspace mapping validation failed: {0:?}")]
    InvalidMapping(Vec<MappingProblem>),
}

/// UI-neutral workspace. Collection changes never change mapping answers, and
/// mapping answers never enable or disable collection. The catalog is metadata,
/// not a claim that a source is live or has supplied a reading.
#[derive(Debug, Clone)]
pub struct MappingWorkspace {
    review: ReviewSession,
    catalog: BTreeMap<SignalKey, SourceChannel>,
    discovered: BTreeSet<SignalKey>,
    original_collection: BTreeSet<SignalKey>,
    collection: BTreeSet<SignalKey>,
    selected: BTreeSet<SignalKey>,
    base: WorkspaceBase,
}

impl MappingWorkspace {
    /// Opens from discovery metadata plus configured channels. A partial browse
    /// never removes already configured channels. Conflicting encodings require
    /// explicit resolution rather than silently changing collection.
    pub fn new(
        review: ReviewSession,
        discovered: Vec<SourceChannel>,
        configured: Vec<SourceChannel>,
        base: WorkspaceBase,
    ) -> Result<Self, WorkspaceError> {
        base.validate()?;
        let mut catalog = BTreeMap::new();
        let mut discovered_keys = BTreeSet::new();
        for channel in discovered {
            let key = SignalKey::of(&channel);
            if !discovered_keys.insert(key.clone()) {
                return Err(WorkspaceError::DuplicateSource(key));
            }
            catalog.insert(key, channel);
        }
        let mut collection = BTreeSet::new();
        for channel in configured {
            let key = SignalKey::of(&channel);
            if !collection.insert(key.clone()) || catalog.get(&key).is_some_and(|c| c != &channel) {
                return Err(WorkspaceError::DuplicateSource(key));
            }
            catalog.insert(key, channel);
        }
        let workspace = Self {
            review,
            catalog,
            discovered: discovered_keys,
            original_collection: collection.clone(),
            collection,
            selected: BTreeSet::new(),
            base,
        };
        workspace.validate_rows()?;
        Ok(workspace)
    }

    fn validate_rows(&self) -> Result<(), WorkspaceError> {
        let mut keys = BTreeSet::new();
        for entry in self.review.entries() {
            let key = SignalKey::of_row(&entry.row)?;
            if !self.catalog.contains_key(&key) {
                return Err(WorkspaceError::UnknownSource(key));
            }
            if !keys.insert(key.clone()) {
                return Err(WorkspaceError::DuplicateSource(key));
            }
        }
        Ok(())
    }

    /// Accept only the compatible unreviewed proposals. Check every expected
    /// row first so a stale preview cannot partially overwrite the draft.
    pub fn accept_template(
        &mut self,
        proposal: &crate::mapping_template::TemplateProposal,
    ) -> Result<usize, crate::mapping_template::TemplateError> {
        let snapshot = self.review.snapshot();
        for (key, before, _) in &proposal.changes {
            if !snapshot
                .rows
                .iter()
                .any(|row| SignalKey::of_row(row).ok().as_ref() == Some(key) && row == before)
            {
                return Err(crate::mapping_template::TemplateError::Stale(key.clone()));
            }
        }
        for (key, _, after) in &proposal.changes {
            if let Some(entry) = self
                .review
                .entries_mut()
                .iter_mut()
                .find(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(key))
            {
                entry.row = after.clone();
                entry.answer = Some(MappingStatus::Suggested);
                entry.approval = None;
            }
        }
        Ok(proposal.changes.len())
    }

    /// Restore observed-metadata flags after reopening or merging a browse.
    /// Unseen sources remain in the catalog/collection; no deletion is implied.
    pub fn set_discovered(&mut self, keys: BTreeSet<SignalKey>) -> Result<(), WorkspaceError> {
        for key in &keys {
            if !self.catalog.contains_key(key) {
                return Err(WorkspaceError::UnknownSource(key.clone()));
            }
        }
        self.discovered = keys;
        Ok(())
    }

    /// Opening bases; discovery must never restamp them after another apply.
    pub fn base(&self) -> &WorkspaceBase {
        &self.base
    }
    /// Known source metadata, including previously configured unseen channels.
    pub fn catalog(&self) -> Vec<SourceChannel> {
        self.catalog.values().cloned().collect()
    }
    /// Collection at open time, retained for coherent previews after reopening.
    pub fn original_collection(&self) -> Vec<SourceChannel> {
        self.original_collection
            .iter()
            .filter_map(|key| self.catalog.get(key).cloned())
            .collect()
    }
    /// Current desired collection, including unresolved signals.
    pub fn collection(&self) -> Vec<SourceChannel> {
        self.collection
            .iter()
            .filter_map(|key| self.catalog.get(key).cloned())
            .collect()
    }
    /// Per-row answer, without changing the explicit bulk selection/category.
    pub fn answer_row(
        &mut self,
        key: &SignalKey,
        status: MappingStatus,
    ) -> Result<(), WorkspaceError> {
        let index = self
            .review
            .entries()
            .iter()
            .position(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(key))
            .ok_or_else(|| WorkspaceError::UnknownSource(key.clone()))?;
        self.review.answer(index, status);
        Ok(())
    }
    /// Edit one semantic field; source identity and answer are never editable cells.
    pub fn edit_row(
        &mut self,
        key: &SignalKey,
        field: RowField,
        value: &str,
    ) -> Result<(), WorkspaceError> {
        if !self
            .review
            .schema()
            .edit_fields()
            .iter()
            .any(|name| name == field.column())
        {
            return Err(WorkspaceError::InvalidField(field.column().into()));
        }
        let entry = self
            .review
            .entries_mut()
            .iter_mut()
            .find(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(key))
            .ok_or_else(|| WorkspaceError::UnknownSource(key.clone()))?;
        entry.row.set_cell(field.column(), value.to_owned());
        Ok(())
    }

    /// Semantic editor descriptors from the same schema used for validation and serialization.
    pub fn row_fields(&self) -> Vec<RowField> {
        self.review
            .schema()
            .edit_fields()
            .iter()
            .map(|name| RowField::new(name, self.review.schema().label(name)))
            .collect()
    }
    /// Explicitly declared bulk-editable fields.
    pub fn shared_fields(&self) -> Vec<SharedField> {
        self.review
            .schema()
            .shared_fields()
            .iter()
            .map(|name| RowField::new(name, self.review.schema().label(name)))
            .collect()
    }
    /// Current answers and edits, using the same model as CSV review.
    pub fn review(&self) -> &ReviewSession {
        &self.review
    }

    /// Whether the last browse observed this source; does not mean live data.
    pub fn was_discovered(&self, key: &SignalKey) -> bool {
        self.discovered.contains(key)
    }

    /// Desired collection decision, independent of its mapping answer.
    pub fn is_collected(&self, key: &SignalKey) -> bool {
        self.collection.contains(key)
    }

    /// Selected identities; changing a display filter does not mutate this set.
    pub fn selected(&self) -> &BTreeSet<SignalKey> {
        &self.selected
    }

    /// Clears the explicit selection without changing collection or answers.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    /// Selects or deselects one review row by identity. Invalid selections leave
    /// the existing selection unchanged.
    pub fn select(&mut self, key: SignalKey, selected: bool) -> Result<(), WorkspaceError> {
        if !self
            .review
            .entries()
            .iter()
            .any(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(&key))
        {
            return Err(WorkspaceError::UnknownSource(key));
        }
        if selected {
            self.selected.insert(key);
        } else {
            self.selected.remove(&key);
        }
        Ok(())
    }

    /// Explicitly replaces the selection with all rows matching a filter.
    pub fn select_filtered(&mut self, filter: &ReviewFilter) {
        self.selected = self
            .review
            .entries()
            .iter()
            .filter(|e| filter.matches(e))
            .filter_map(|e| SignalKey::of_row(&e.row).ok())
            .collect();
    }

    /// Selects one equipment using its full place AND connection, preventing
    /// accidental cross-line edits when equipment names are reused.
    pub fn select_equipment(&mut self, device: &DeviceId, asset: &AssetKey) {
        self.selected = self
            .review
            .entries()
            .iter()
            .filter(|e| {
                e.row.device == device.as_str()
                    && AssetKey::of(&e.row, self.review.schema()).as_ref() == Some(asset)
            })
            .filter_map(|e| SignalKey::of_row(&e.row).ok())
            .collect();
    }

    /// Enables/disables collection for exactly the explicit selection; does not
    /// approve mappings or change the discoverable source catalog.
    pub fn collect_selected(&mut self, enabled: bool) -> usize {
        for key in &self.selected {
            if enabled {
                self.collection.insert(key.clone());
            } else {
                self.collection.remove(key);
            }
        }
        self.selected.len()
    }

    /// Answers exactly the explicit selection. Bulk approval retains the core's
    /// BulkFilter category; no new history encoding is introduced here.
    pub fn answer_selected(&mut self, status: MappingStatus) -> usize {
        for entry in self.review.entries_mut() {
            if SignalKey::of_row(&entry.row).is_ok_and(|key| self.selected.contains(&key)) {
                entry.answer = Some(status);
                entry.approval =
                    (status == MappingStatus::Confirmed).then_some(ApprovalCategory::BulkFilter);
            }
        }
        self.selected.len()
    }

    /// Assigns a shared field; never copies a per-signal name or approves a row.
    /// Existing core mapping/ontology checks still validate the result.
    pub fn edit_selected(&mut self, field: SharedField, value: &str) -> usize {
        if !self
            .review
            .schema()
            .shared_fields()
            .iter()
            .any(|name| name == field.column())
        {
            return 0;
        }
        for entry in self.review.entries_mut() {
            if SignalKey::of_row(&entry.row).is_ok_and(|key| self.selected.contains(&key)) {
                entry.row.set_cell(field.column(), value.to_owned());
            }
        }
        self.selected.len()
    }

    /// Validate and assemble one draft against the captured active context.
    pub fn prepare_context(
        &self,
        engine: &crate::schema_pack::Engine,
    ) -> Result<WorkspaceRevision, WorkspaceError> {
        self.prepare_checked(|catalog, mapped| {
            crate::context_mapping::check(engine, catalog, mapped)
        })
    }
    fn prepare_checked(
        &self,
        check: impl FnOnce(
            &[SourceChannel],
            &[crate::RawMappingRow],
        ) -> Result<Vec<crate::ChannelMapping>, Vec<MappingProblem>>,
    ) -> Result<WorkspaceRevision, WorkspaceError> {
        self.validate_rows()?;
        let mapping = self.review.snapshot();
        let mapped: Vec<_> = mapping
            .rows
            .iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .cloned()
            .collect();
        let catalog: Vec<_> = self.catalog.values().cloned().collect();
        check(&catalog, &mapped).map_err(WorkspaceError::InvalidMapping)?;
        let mapped_keys: BTreeSet<_> = mapped
            .iter()
            .map(SignalKey::of_row)
            .collect::<Result<_, _>>()?;
        let channels = |keys: &BTreeSet<SignalKey>| {
            keys.iter()
                .filter_map(|key| self.catalog.get(key).cloned())
                .collect::<Vec<_>>()
        };
        Ok(WorkspaceRevision {
            base: self.base.clone(),
            mapping,
            collection: channels(&self.collection),
            collection_changes: CollectionChanges {
                enabled: channels(
                    &self
                        .collection
                        .difference(&self.original_collection)
                        .cloned()
                        .collect(),
                ),
                disabled: channels(
                    &self
                        .original_collection
                        .difference(&self.collection)
                        .cloned()
                        .collect(),
                ),
            },
            publishable: channels(
                &self
                    .collection
                    .intersection(&mapped_keys)
                    .cloned()
                    .collect(),
            ),
        })
    }
}

/// Configured connection, not a claim of a current session or live readings.
#[derive(Debug, Clone)]
pub struct WorkspaceConnection {
    /// Connection's stable configured ID.
    pub id: DeviceId,
    /// Credential-free display summary.
    pub description: String,
}

/// A resumed or freshly discovered draft plus a truthful metadata summary.
pub struct WorkspaceLoad {
    /// This exact returned state is retained on disk; false requires save.
    pub saved: bool,
    /// Shared collection/mapping state; never a second front-end model.
    pub workspace: MappingWorkspace,
    /// Limits, stale discovery or other notices to display.
    pub notice: String,
}

mod shared_edit;
pub use shared_edit::{FieldEdit, SharedChange, SharedEditError, SharedEditPlan};
