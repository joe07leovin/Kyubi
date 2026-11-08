//! Shared adapter picker and settings controller. No protocol/vendor branches.
use crate::{theme::Theme, workspace_render::panel};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_core::{
    connection_setup::{SetupAdapter, SetupDraft, SetupReport, SetupReview},
    ports::WorkspaceIo,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Paragraph, Row, Table, TableState, Wrap},
};

/// One retained setup operation, independent of mapping drafts.
#[derive(Debug, Clone)]
pub struct SetupScreen {
    adapters: Vec<SetupAdapter>,
    selected: usize,
    draft: Option<SetupDraft>,
    immutable: Vec<String>,
    editing: bool,
    component: bool,
    context: Option<SetupReport>,
    field: usize,
    pending: bool,
    tested: bool,
    result: Option<Result<SetupReport, String>>,
    review: Option<SetupReview>,
    configured: bool,
    actions_open: bool,
    action_cursor: usize,
    action_review: Option<String>,
    working_action: bool,
    action_report: bool,
    report_scroll: u16,
}
impl SetupScreen {
    /// Keep focus on the edited source after the shared save action.
    pub fn is_source_edit(&self) -> bool {
        self.context.is_some() && !self.component
    }
    /// Retain the current signal selection when any owner-bound policy closes.
    pub fn preserves_selection(&self) -> bool {
        self.context.is_some()
    }
    /// Existing component policy picker, separate from ingress installation/setup.
    pub fn for_components(adapters: Vec<SetupAdapter>) -> Self {
        let mut form = Self::new(adapters);
        form.component = true;
        form
    }
    /// Reuse the form for an owner-bound source; identity is not editable input.
    pub fn for_source(
        editor: kyubi_core::connection_setup::SettingsEditor,
    ) -> Result<Self, String> {
        let mut form = Self::for_edit(vec![editor.adapter], editor.draft, Vec::new())?;
        form.result = Some(Ok(editor.context.clone()));
        form.context = Some(editor.context);
        Ok(form)
    }
    /// Reuse the declared form for settings whose identity is fixed by the host.
    pub fn for_edit(
        adapters: Vec<SetupAdapter>,
        draft: SetupDraft,
        immutable: Vec<String>,
    ) -> Result<Self, String> {
        let mut form = Self::from_draft(adapters, draft)?;
        if immutable.iter().any(|id| {
            !form.adapters[form.selected]
                .fields
                .iter()
                .any(|f| &f.id == id)
        }) {
            return Err("Invalid immutable settings declaration".into());
        }
        form.immutable = immutable;
        form.editing = true;
        form.result = Some(Ok(SetupReport {
            summary: "Edit connection settings".into(),
            details: vec![("Identity".into(), "Identity fields are read-only. Test, review and confirm changes. Saving does not prove runtime activation; review the owner's activation details.".into())],
        }));
        Ok(form)
    }
    /// Open a validated candidate in the same form, with testing/review still required.
    pub fn from_draft(adapters: Vec<SetupAdapter>, draft: SetupDraft) -> Result<Self, String> {
        let mut form = Self::new(adapters);
        let at = form
            .adapters
            .iter()
            .position(|adapter| adapter.id == draft.adapter)
            .ok_or_else(|| "Adapter is unavailable or its declaration is invalid".to_owned())?;
        form.adapters[at].validate_draft_details(&draft)?;
        form.selected = at;
        form.draft = Some(draft);
        Ok(form)
    }
    /// Invalid/ambiguous declarations fail closed before editable forms open.
    pub fn new(adapters: Vec<SetupAdapter>) -> Self {
        let mut names = std::collections::BTreeSet::new();
        let valid = adapters
            .iter()
            .all(|adapter| adapter.validate().is_ok() && names.insert(&adapter.id));
        Self {
            adapters: if valid { adapters } else { Vec::new() },
            selected: 0,
            draft: None,
            immutable: Vec::new(),
            editing: false,
            component: false,
            context: None,
            field: 0,
            pending: false,
            tested: false,
            result: if valid {
                None
            } else {
                Some(Err(
                    "Invalid or duplicate installed adapter declaration".into()
                ))
            },
            review: None,
            configured: false,
            actions_open: false,
            action_cursor: 0,
            action_review: None,
            working_action: false,
            action_report: false,
            report_scroll: 0,
        }
    }
    /// Poll only the setup worker; terminal input never performs network I/O.
    pub fn poll(&mut self, io: &mut dyn WorkspaceIo) -> bool {
        if self.pending
            && let Some(result) = if self.working_action {
                io.poll_setup_action()
            } else {
                io.poll_setup_test()
            }
        {
            self.pending = false;
            self.tested = !self.working_action && result.is_ok();
            self.action_report = self.working_action && result.is_ok();
            self.report_scroll = 0;
            self.working_action = false;
            self.result = Some(result);
            return true;
        }
        false
    }
    /// Distinguish successful configuration from simply leaving the form.
    pub fn did_configure(&self) -> bool {
        self.configured
    }
    /// Whether the exact current settings passed their read-only test.
    pub fn ready_for_review(&self) -> bool {
        self.tested && !self.pending
    }
    /// Whether an explicit review is waiting for confirmation.
    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }
    /// True closes the form. Activation messages go back to the workspace.
    pub fn key(
        &mut self,
        key: KeyEvent,
        io: &mut dyn WorkspaceIo,
        message: &mut String,
        has_mapping_edits: bool,
    ) -> bool {
        if self.pending {
            return key.code == KeyCode::Esc;
        }
        if self.action_report || self.review.is_some() {
            match key.code {
                KeyCode::Down => {
                    self.report_scroll = self.report_scroll.saturating_add(1);
                    return false;
                }
                KeyCode::Up => {
                    self.report_scroll = self.report_scroll.saturating_sub(1);
                    return false;
                }
                KeyCode::PageDown => {
                    self.report_scroll = self.report_scroll.saturating_add(5);
                    return false;
                }
                KeyCode::PageUp => {
                    self.report_scroll = self.report_scroll.saturating_sub(5);
                    return false;
                }
                _ => {}
            }
        }
        if self.action_report {
            if key.code == KeyCode::Esc {
                self.action_report = false;
            }
            return false;
        }
        if let Some(review) = &self.review {
            match key.code {
                KeyCode::Esc => {
                    self.review = None;
                    self.action_review = None;
                }
                KeyCode::Char('y') => {
                    if let Some(draft) = &self.draft {
                        if let Some(action) = &self.action_review {
                            match io.start_setup_action(draft, action, &review.digest) {
                                Ok(()) => {
                                    self.pending = true;
                                    self.working_action = true;
                                    self.tested = false;
                                    self.result = None;
                                }
                                Err(error) => self.result = Some(Err(error)),
                            }
                            self.review = None;
                            self.action_review = None;
                            return false;
                        }
                        match io.confirm_setup(draft, &review.digest) {
                            Ok(result) => {
                                *message = result;
                                self.configured = true;
                                return true;
                            }
                            Err(error) => {
                                self.result = Some(Err(error));
                                self.review = None;
                                self.tested = false;
                            }
                        }
                    }
                }
                _ => {}
            }
            return false;
        }
        if self.actions_open {
            if key.code == KeyCode::Esc {
                self.actions_open = false;
                return false;
            }
            if let (Some(adapter), Some(draft)) = (self.adapters.get(self.selected), &self.draft) {
                match key.code {
                    KeyCode::Up => self.action_cursor = self.action_cursor.saturating_sub(1),
                    KeyCode::Down => {
                        self.action_cursor =
                            (self.action_cursor + 1).min(adapter.actions.len().saturating_sub(1))
                    }
                    KeyCode::Enter => {
                        if let Some(action) = adapter.actions.get(self.action_cursor) {
                            match adapter
                                .validate_draft_details(draft)
                                .and_then(|()| io.review_setup_action(draft, &action.id))
                            {
                                Ok(review) => {
                                    self.report_scroll = 0;
                                    self.review = Some(review);
                                    self.action_review = Some(action.id.clone());
                                }
                                Err(error) => self.result = Some(Err(error)),
                            }
                        }
                        self.actions_open = false;
                    }
                    _ => {}
                }
            }
            return false;
        }
        if key.code == KeyCode::Esc {
            if self.editing {
                return true;
            }
            if self.draft.take().is_some() {
                self.result = None;
                self.tested = false;
                return false;
            }
            return true;
        }
        let Some(adapter) = self.adapters.get(self.selected) else {
            return false;
        };
        let Some(draft) = &mut self.draft else {
            match key.code {
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => {
                    self.selected = self
                        .selected
                        .saturating_add(1)
                        .min(self.adapters.len().saturating_sub(1))
                }
                KeyCode::Enter => {
                    if self.component {
                        match io
                            .edit_component_settings(&adapter.id)
                            .and_then(Self::for_source)
                        {
                            Ok(mut form) => {
                                form.component = true;
                                *self = form;
                            }
                            Err(error) => self.result = Some(Err(error)),
                        }
                        return false;
                    }
                    match adapter.initial_draft() {
                        Ok(draft) => self.draft = Some(draft),
                        Err(error) => self.result = Some(Err(error.into())),
                    }
                    self.field = 0;
                }
                _ => {}
            }
            return false;
        };
        if self.immutable.contains(&adapter.fields[self.field].id)
            && matches!(
                key.code,
                KeyCode::Backspace | KeyCode::Left | KeyCode::Right | KeyCode::Char(_)
            )
            && !key.modifiers.contains(KeyModifiers::CONTROL)
        {
            self.result = Some(Err(
                "Identity field is read-only in the settings editor".into()
            ));
            return false;
        }
        match key.code {
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                let field = &adapter.fields[self.field];
                self.result = Some(Ok(SetupReport {
                    summary: "Setting details".into(),
                    details: vec![
                        ("Setting".into(), field.label.clone()),
                        (
                            "Value".into(),
                            field.display_value(
                                draft.values.get(&field.id).map_or("", String::as_str),
                            ),
                        ),
                        ("Help".into(), field.help.clone()),
                        ("Allowed values".into(), field.constraints()),
                    ],
                }));
                if let (Some(context), Some(Ok(report))) = (&self.context, &mut self.result) {
                    report.details.extend(context.details.clone());
                }
                self.report_scroll = 0;
                self.action_report = true;
            }
            KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if adapter.actions.is_empty() {
                    self.result = Some(Err("This configuration owner has no preparation actions. Edit values, Enter checks them, Ctrl+R reviews changes.".into()));
                } else {
                    self.actions_open = true;
                    self.action_cursor = 0;
                    self.result = None;
                }
            }
            KeyCode::Tab | KeyCode::Down => self.field = (self.field + 1) % adapter.fields.len(),
            KeyCode::BackTab | KeyCode::Up => {
                self.field = self
                    .field
                    .checked_sub(1)
                    .unwrap_or(adapter.fields.len() - 1)
            }
            KeyCode::Enter => {
                let result = adapter
                    .validate_draft_details(draft)
                    .and_then(|()| io.start_setup_test(draft));
                self.tested = false;
                match result {
                    Ok(()) => {
                        self.pending = true;
                        self.result = None;
                    }
                    Err(error) => self.result = Some(Err(error)),
                }
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if has_mapping_edits {
                    self.result = Some(Err(
                        "Resolve the existing mapping draft before reviewing a connection".into(),
                    ));
                } else if !self.tested {
                    self.result = Some(Err("Test these exact settings before review".into()));
                } else {
                    match io.review_setup(draft) {
                        Ok(review) => {
                            self.report_scroll = 0;
                            self.review = Some(review)
                        }
                        Err(error) => self.result = Some(Err(error)),
                    }
                }
            }
            KeyCode::Left | KeyCode::Right => {
                let field = &adapter.fields[self.field];
                if let Some(value) = draft.values.get_mut(&field.id)
                    && let Some(next) = field.cycle(value, key.code == KeyCode::Right)
                {
                    *value = next;
                    self.tested = false;
                    self.result = None;
                }
            }
            KeyCode::Backspace => {
                if let Some(value) = draft.values.get_mut(&adapter.fields[self.field].id) {
                    value.pop();
                }
                self.tested = false;
                self.result = None;
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && !ch.is_control() =>
            {
                let field = &adapter.fields[self.field];
                if let Some(value) = draft.values.get_mut(&field.id) {
                    if value.len().saturating_add(ch.len_utf8()) <= field.max_bytes.get() {
                        value.push(ch);
                        self.result = None;
                    } else {
                        self.result = Some(Err("Input byte limit reached".into()));
                    }
                }
                self.tested = false;
            }
            _ => {}
        }
        false
    }
    /// Shared themed tables/details and explicit progress, never raw JSON.
    pub fn render(&self, frame: &mut Frame, area: Rect, t: Theme) {
        let sections = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(5),
            Constraint::Length(1),
        ])
        .split(area);
        let stage = if self.review.is_some() {
            "Review"
        } else if self.pending {
            if self.working_action {
                "Preparing…"
            } else {
                if self.component {
                    "Checking…"
                } else {
                    "Testing…"
                }
            }
        } else if self.actions_open {
            "Adapter preparation"
        } else if self.action_report {
            "Details"
        } else if self.draft.is_some() {
            "Settings"
        } else if self.component {
            "Choose owner"
        } else {
            "Choose adapter"
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    if self.component {
                        "Component settings  "
                    } else if self.context.is_some() {
                        "Edit source  "
                    } else if self.editing {
                        "Edit connection  "
                    } else {
                        "Add connection  "
                    },
                    t.heading(),
                ),
                Span::styled(stage, t.accent()),
            ]))
            .block(panel(" Connection setup ", t)),
            sections[0],
        );
        if let Some(report) = self
            .review
            .as_ref()
            .map(|review| &review.report)
            .or_else(|| {
                if self.action_report {
                    self.result.as_ref().and_then(|result| result.as_ref().ok())
                } else {
                    None
                }
            })
        {
            let lines = report
                .details
                .iter()
                .flat_map(|(label, value)| {
                    std::iter::once(Line::styled(label, t.accent()))
                        .chain(value.lines().map(Line::from))
                        .chain(std::iter::once(Line::from("")))
                })
                .collect::<Vec<_>>();
            frame.render_widget(
                Paragraph::new(lines)
                    .wrap(Wrap { trim: false })
                    .scroll((self.report_scroll, 0))
                    .block(panel(&report.summary, t)),
                sections[1],
            );
        } else if self.actions_open {
            let rows = self
                .adapters
                .get(self.selected)
                .into_iter()
                .flat_map(|adapter| adapter.actions.iter())
                .map(|action| Row::new([action.label.as_str()]));
            frame.render_stateful_widget(
                Table::new(rows, [Constraint::Percentage(100)])
                    .row_highlight_style(t.selection())
                    .block(panel(" Adapter actions (explicit review required) ", t)),
                sections[1],
                &mut TableState::default().with_selected(Some(self.action_cursor)),
            );
        } else if let Some(draft) = &self.draft {
            if let Some(adapter) = self.adapters.get(self.selected) {
                let rows = adapter.fields.iter().enumerate().map(|(index, field)| {
                    let label = format!(
                        "{}{}",
                        field.label,
                        if self.immutable.contains(&field.id) {
                            " [fixed]"
                        } else if field.required {
                            " *"
                        } else {
                            ""
                        }
                    );
                    let value = draft.values.get(&field.id).map_or("", String::as_str);
                    let row = Row::new(vec![label, field.display_value(value)]);
                    if index == self.field {
                        row.style(t.selection())
                    } else {
                        row
                    }
                });
                frame.render_stateful_widget(
                    Table::new(
                        rows,
                        [Constraint::Percentage(35), Constraint::Percentage(65)],
                    )
                    .block(panel(&adapter.label, t)),
                    sections[1],
                    &mut TableState::default().with_selected(Some(self.field)),
                );
            }
        } else {
            let rows = self.adapters.iter().enumerate().map(|(index, adapter)| {
                let row = Row::new([adapter.label.as_str(), adapter.description.as_str()]);
                if index == self.selected {
                    row.style(t.selection())
                } else {
                    row
                }
            });
            frame.render_stateful_widget(
                Table::new(
                    rows,
                    [Constraint::Percentage(25), Constraint::Percentage(75)],
                )
                .block(panel(
                    if self.component {
                        " Configuration owners "
                    } else {
                        " Installed adapters "
                    },
                    t,
                )),
                sections[1],
                &mut TableState::default().with_selected(Some(self.selected)),
            );
        }
        let mut lines = Vec::new();
        if self.pending {
            lines.push(Line::styled(
                    if self.working_action {"Applying the approved local action… Esc leaves it running in the background."} else if self.component {"Checking settings… Esc leaves the form; the bounded check finishes in the background."} else {"Testing connection… Esc leaves the form; the bounded test finishes in the background."},
                t.warning(),
            ));
        } else if let Some(result) = &self.result {
            match result {
                Ok(report) => {
                    lines.push(Line::styled(&report.summary, t.success()));
                    lines.extend(report.details.iter().flat_map(|(label, value)| {
                        format!("{label}: {value}")
                            .lines()
                            .map(|line| Line::from(line.to_owned()))
                            .collect::<Vec<_>>()
                    }));
                }
                Err(error) => lines.push(Line::styled(error, t.failure())),
            }
        } else if let Some(adapter) = self.adapters.get(self.selected) {
            if self.draft.is_some() {
                let field = &adapter.fields[self.field];
                lines.push(Line::from(field.help.as_str()));
                lines.push(Line::styled(field.constraints(), t.dim()));
            } else {
                lines.push(Line::from(adapter.description.as_str()));
            }
        } else {
            lines.push(Line::from(
                "No installed adapters provide connection setup.",
            ));
        }
        let hint = Line::styled(
            if self.action_report {
                "↑↓/PgDn Details | Esc Settings"
            } else if self.actions_open {
                "↑↓ Select action | Enter Review | Esc Back"
            } else if self.review.is_some() {
                "↑↓/PgDn Details | y Confirm reviewed action | Esc Back"
            } else if self.component && self.draft.is_some() {
                "Tab Field | Ctrl+D Details | Enter Check | Ctrl+R Review | Esc Back"
            } else if self.editing {
                "Tab Field | Ctrl+D Details | Enter Test | Ctrl+R Review | Esc Back"
            } else if self.draft.is_some() {
                "Tab Field | ←→ Choice | Ctrl+P Prepare | Enter Test | Ctrl+R Review | Esc Back"
            } else {
                if self.component {
                    "↑↓ Select owner | Enter Edit settings | Esc Back"
                } else {
                    "↑↓ Select adapter | Enter Configure | Esc Back"
                }
            },
            t.accent(),
        );
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel(" Status / actions ", t)),
            sections[2],
        );
        frame.render_widget(Paragraph::new(hint), sections[3]);
    }
}
