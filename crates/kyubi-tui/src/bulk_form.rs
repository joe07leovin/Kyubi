//! Staged shared-field form. Only the core preview can commit edits to a draft.
use crate::workspace::{Screen, WorkspaceApp};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_context::mapping_workspace::{FieldEdit, SharedChange, SharedEditPlan, SharedField};

/// The same shared fields are available in the individual editor.
pub const FIELDS: [SharedField; 5] = [
    SharedField::Site,
    SharedField::Area,
    SharedField::ProcessUnit,
    SharedField::Equipment,
    SharedField::EquipmentClass,
];
/// One staged form, including a separate cancellable text input buffer.
#[derive(Debug, Clone)]
pub struct BulkForm {
    /// Keep/Set/Clear choices in the same order as FIELDS.
    pub fields: Vec<SharedChange>,
    /// Focused field or final Preview action.
    pub cursor: usize,
    /// Whether a text input is active.
    pub editing: bool,
    /// Uncommitted text, restored to a field only by Enter.
    pub input: String,
    /// Validation guidance shown without closing the form.
    pub message: String,
}
impl Default for BulkForm {
    fn default() -> Self {
        Self {
            fields: FIELDS
                .iter()
                .map(|field| SharedChange {
                    field: *field,
                    edit: FieldEdit::Keep,
                })
                .collect(),
            cursor: 0,
            editing: false,
            input: String::new(),
            message: "Keep preserves each signal's current value, including mixed values.".into(),
        }
    }
}
impl WorkspaceApp {
    pub(crate) fn bulk_form_key(&mut self, key: KeyEvent, mut form: BulkForm) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        if form.editing {
            match key.code {
                KeyCode::Esc => {
                    form.editing = false;
                    form.input.clear();
                }
                KeyCode::Enter => {
                    if form.input.trim().is_empty() {
                        form.message =
                            "Empty input is not Clear. Esc returns; choose Clear explicitly."
                                .into();
                    } else if let Some(field) = form.fields.get_mut(form.cursor) {
                        field.edit = FieldEdit::Set(form.input.clone());
                        form.editing = false;
                        form.input.clear();
                        form.message =
                            "Value staged. Edit another field, or choose Preview changes.".into();
                        form.cursor = (form.cursor + 1).min(FIELDS.len());
                    }
                }
                KeyCode::Backspace => {
                    form.input.pop();
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    form.input.push(c)
                }
                _ => {}
            }
            self.screen = Screen::BulkFields(form);
            return;
        }
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Up | KeyCode::BackTab => {
                form.cursor = form.cursor.checked_sub(1).unwrap_or(FIELDS.len())
            }
            KeyCode::Down | KeyCode::Tab => form.cursor = (form.cursor + 1) % (FIELDS.len() + 1),
            KeyCode::Char(' ') if form.cursor < FIELDS.len() => {
                if let Some(field) = form.fields.get_mut(form.cursor) {
                    match &field.edit {
                        FieldEdit::Keep => {
                            form.editing = true;
                            form.input.clear();
                        }
                        FieldEdit::Set(_) => field.edit = FieldEdit::Clear,
                        FieldEdit::Clear => field.edit = FieldEdit::Keep,
                    }
                }
            }
            KeyCode::Enter if form.cursor < FIELDS.len() => {
                form.input = match form.fields.get(form.cursor).map(|field| &field.edit) {
                    Some(FieldEdit::Set(v)) => v.clone(),
                    _ => String::new(),
                };
                form.editing = true;
            }
            KeyCode::Enter | KeyCode::F(2) => {
                if let Some(workspace) = &self.draft {
                    match workspace.preview_shared_edits(form.fields.clone()) {
                        Ok(plan) => {
                            self.screen = Screen::BulkFieldsConfirm {
                                form,
                                plan,
                                scroll: 0,
                            };
                            return;
                        }
                        Err(error) => form.message = error.to_string(),
                    }
                }
            }
            KeyCode::Char('c') if form.cursor < FIELDS.len() => {
                if let Some(field) = form.fields.get_mut(form.cursor) {
                    field.edit = FieldEdit::Clear;
                }
            }
            KeyCode::Char('k') if form.cursor < FIELDS.len() => {
                if let Some(field) = form.fields.get_mut(form.cursor) {
                    field.edit = FieldEdit::Keep;
                }
            }
            _ => {}
        }
        self.screen = Screen::BulkFields(form);
    }
}
/// Readable before/after summary for one immutable selection, with no mutation.
pub fn preview_text(plan: &SharedEditPlan, hidden: usize) -> String {
    let mut text = format!(
        "{} selected signals ({} hidden)\n\n",
        plan.targets().len(),
        hidden
    );
    let kept = plan
        .changes()
        .iter()
        .filter(|c| c.edit == FieldEdit::Keep)
        .map(|c| c.field.label())
        .collect::<Vec<_>>();
    if !kept.is_empty() {
        text.push_str(&format!("Unchanged: {}\n\n", kept.join(", ")));
    }
    for change in plan.changes().iter().filter(|c| c.edit != FieldEdit::Keep) {
        let values = plan
            .before()
            .map(|row| row.cell(change.field.column()).to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        let before = if values.len() > 1 {
            "mixed values".into()
        } else {
            values
                .first()
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| "empty".into())
        };
        let after = match &change.edit {
            FieldEdit::Keep => "Keep unchanged".into(),
            FieldEdit::Set(value) => format!("Set: {value}"),
            FieldEdit::Clear => "Clear explicitly".into(),
        };
        text.push_str(&format!(
            "{}\n  Before: {}\n  After: {}\n\n",
            change.field.label(),
            before,
            after
        ));
    }
    text.push_str("Targets (source identities unchanged):\n");
    for target in plan.targets().iter().take(12) {
        text.push_str(&format!("  {}:{}\n", target.device, target.address));
    }
    if plan.targets().len() > 12 {
        text.push_str(&format!(
            "  and {} more explicitly selected signals\n",
            plan.targets().len() - 12
        ));
    }
    text.push_str("\ny: update draft once   Esc: back to form\nAnswers and collection stay unchanged. s saves later; a activates later.");
    text
}
