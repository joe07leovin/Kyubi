//! Atomic draft edits, independent of terminal state, serialization and activation.
use super::{MappingWorkspace, SharedField, SignalKey};
use crate::mapping_rules::RawMappingRow;
use std::collections::BTreeSet;

/// A field must distinguish preserving a mixed selection from clearing it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FieldEdit {
    /// Preserve each row's existing value, including mixed values.
    #[default]
    Keep,
    /// Assign one explicit nonblank value to every selected row.
    Set(String),
    /// Explicitly clear the value on every selected row.
    Clear,
}
/// One requested shared-field edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedChange {
    /// Shared semantic field, never a source identity.
    pub field: SharedField,
    /// Preserve, set or explicitly clear.
    pub edit: FieldEdit,
}
/// Immutable preview bound to exact source identities and before-values.
#[derive(Debug, Clone)]
pub struct SharedEditPlan {
    selected: BTreeSet<SignalKey>,
    before: Vec<(SignalKey, RawMappingRow)>,
    changes: Vec<SharedChange>,
}
impl SharedEditPlan {
    /// Complete target identities, including selected signals hidden by a filter.
    pub fn targets(&self) -> &BTreeSet<SignalKey> {
        &self.selected
    }
    /// Requested changes, retaining explicit Keep decisions.
    pub fn changes(&self) -> &[SharedChange] {
        &self.changes
    }
    /// Exact selected rows as they existed when this preview was built.
    pub fn before(&self) -> impl Iterator<Item = &RawMappingRow> {
        self.before.iter().map(|(_, row)| row)
    }
}
/// Preview errors never partially change a draft.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SharedEditError {
    /// The captured pack does not grant bulk editing for this field.
    #[error("field is not bulk-editable in the active schema")]
    UnknownField,
    /// A bulk action requires explicit target selection.
    #[error("select signals before editing shared fields")]
    EmptySelection,
    /// Keeping all fields is not an edit operation.
    #[error("no changes selected; choose Set or Clear for at least one field")]
    NoChanges,
    /// A field cannot carry two conflicting decisions.
    #[error("a shared field appears more than once")]
    DuplicateField,
    /// Empty text is never an implicit clearing operation.
    #[error("Set needs a value; choose Clear explicitly to remove a field")]
    EmptyValue,
    /// A preview cannot target different rows or changed metadata.
    #[error("selection or row values changed; reopen the bulk preview; no edits applied")]
    Stale,
}
impl MappingWorkspace {
    /// Stages a shared-field preview only. Collection and mapping approval stay independent.
    pub fn preview_shared_edits(
        &self,
        changes: Vec<SharedChange>,
    ) -> Result<SharedEditPlan, SharedEditError> {
        if self.selected.is_empty() {
            return Err(SharedEditError::EmptySelection);
        }
        let mut fields = BTreeSet::new();
        for change in &changes {
            if !self
                .review
                .schema()
                .shared_fields()
                .iter()
                .any(|name| name == change.field.column())
            {
                return Err(SharedEditError::UnknownField);
            }
            if !fields.insert(change.field.column()) {
                return Err(SharedEditError::DuplicateField);
            }
            if matches!(&change.edit,FieldEdit::Set(value) if value.trim().is_empty()) {
                return Err(SharedEditError::EmptyValue);
            }
        }
        if changes.iter().all(|c| c.edit == FieldEdit::Keep) {
            return Err(SharedEditError::NoChanges);
        }
        let before = self
            .review
            .entries()
            .iter()
            .filter_map(|entry| {
                let key = SignalKey::of_row(&entry.row).ok()?;
                self.selected
                    .contains(&key)
                    .then(|| (key, entry.row.clone()))
            })
            .collect::<Vec<_>>();
        if before.len() != self.selected.len() {
            return Err(SharedEditError::Stale);
        }
        Ok(SharedEditPlan {
            selected: self.selected.clone(),
            before,
            changes,
        })
    }
    /// Commits all staged field edits to the in-memory draft after checking every target.
    /// Saving, shared mapping validation and revision activation remain separate operations.
    pub fn accept_shared_edits(&mut self, plan: &SharedEditPlan) -> Result<usize, SharedEditError> {
        if self.selected != plan.selected {
            return Err(SharedEditError::Stale);
        }
        let current = self
            .review
            .entries()
            .iter()
            .filter_map(|entry| {
                let key = SignalKey::of_row(&entry.row).ok()?;
                plan.selected.contains(&key).then_some((key, &entry.row))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        if plan
            .before
            .iter()
            .any(|(key, row)| current.get(key) != Some(&row))
        {
            return Err(SharedEditError::Stale);
        }
        let mut count = 0;
        for entry in self.review.entries_mut() {
            if SignalKey::of_row(&entry.row).is_ok_and(|key| plan.selected.contains(&key)) {
                let before = entry.row.clone();
                for change in &plan.changes {
                    match &change.edit {
                        FieldEdit::Keep => {}
                        FieldEdit::Set(value) => {
                            entry.row.set_cell(change.field.column(), value.clone())
                        }
                        FieldEdit::Clear => {
                            entry.row.set_cell(change.field.column(), String::new())
                        }
                    }
                }
                count += usize::from(before != entry.row);
            }
        }
        Ok(count)
    }
}
