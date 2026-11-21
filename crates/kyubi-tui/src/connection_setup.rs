//! Shared adapter picker and settings controller. No protocol/vendor branches.
use crate::{theme::Theme, workspace_render::panel};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use kyubi_adapter_contract::connection_setup::{
    SetupAdapter, SetupDraft, SetupReport, SetupReview,
};
use kyubi_context::ports::WorkspaceIo;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Padding, Paragraph, Row, Table, TableState, Wrap},
};
use std::collections::BTreeMap;

// A session keeps one bounded draft per registered identity. Proof is never cached here.
#[derive(Debug, Clone)]
struct RetainedDraft {
    draft: SetupDraft,
    original: SetupDraft,
    immutable: Vec<String>,
    context: Option<SetupReport>,
    field: usize,
    advanced: bool,
    editing: bool,
}
#[derive(Debug, Clone, Copy)]
enum Hit {
    Field(usize),
    Adapter(usize),
    Action(usize),
    Key(KeyCode, KeyModifiers),
}

/// One retained setup operation, independent of mapping drafts.
#[derive(Debug, Clone)]
pub struct SetupScreen {
    adapters: Vec<SetupAdapter>,
    retained: BTreeMap<String, RetainedDraft>,
    original: Option<Box<SetupDraft>>,
    advanced: bool,
    discard: bool,
    hits: Vec<(Rect, Hit)>,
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
    report_back_to_actions: bool,
    report_scroll: u16,
}
impl SetupScreen {
    /// Question marks remain literal input while editing a field.
    pub(crate) fn text_entry(&self) -> bool {
        self.draft.is_some()
            && self.review.is_none()
            && !self.actions_open
            && !self.action_report
            && !self.pending
            && !self.discard
    }
    /// Describe only actions supported by this declared form and current stage.
    pub(crate) fn help_rows(&self) -> Vec<String> {
        let mut rows = vec!["Esc  Back one step; entered values are retained".into()];
        if self.pending {
            rows.push("Wait for the current bounded operation; no automatic retry".into());
        } else if self.review.is_some() {
            rows.push("y  Confirm this exact reviewed action".into());
        } else if self.discard {
            rows.push(
                "y  Discard entered settings; completed certificate actions are not undone".into(),
            );
        } else if self.action_report {
            rows.push("Up/Down / PgDn  Scroll complete evidence".into());
        } else {
            rows.push("Up/Down  Choose an entry".into());
            rows.push("Enter  Open the selected entry".into());
            if self.draft.is_some() {
                rows.extend([
                    "Tab / Shift+Tab  Move between declared settings".into(),
                    "Ctrl+D  Full field details".into(),
                    "Ctrl+R  Review exact checked values".into(),
                ]);
                if self
                    .adapters
                    .get(self.selected)
                    .is_some_and(|adapter| !adapter.actions.is_empty())
                {
                    rows.push("Ctrl+P  Declared preparation actions".into());
                }
            }
            rows.push("Ctrl+X  Review cancellation before discarding".into());
        }
        rows
    }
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
        editor: kyubi_adapter_contract::connection_setup::SettingsEditor,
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
        form.advanced = true;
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
        form.adapters[at]
            .validate_draft_details(&draft)
            .map_err(|error| error.to_string())?;
        form.selected = at;
        form.original = Some(Box::new(draft.clone()));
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
            retained: BTreeMap::new(),
            original: None,
            advanced: false,
            discard: false,
            hits: Vec::new(),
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
            report_back_to_actions: false,
            report_scroll: 0,
        }
    }
    fn changed(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| Some(draft) != self.original.as_deref())
            || self
                .retained
                .values()
                .any(|saved| saved.draft != saved.original)
    }
    fn retain(&mut self) {
        if let (Some(draft), Some(original)) = (self.draft.take(), self.original.take()) {
            self.retained.insert(
                draft.adapter.clone(),
                RetainedDraft {
                    draft,
                    original: *original,
                    immutable: std::mem::take(&mut self.immutable),
                    context: self.context.take(),
                    field: self.field,
                    advanced: self.advanced,
                    editing: self.editing,
                },
            );
        }
        self.tested = false;
        self.review = None;
        self.action_review = None;
        self.result = None;
    }
    fn resume(&mut self, saved: RetainedDraft) {
        self.result = None;
        self.draft = Some(saved.draft);
        self.original = Some(Box::new(saved.original));
        self.immutable = saved.immutable;
        self.context = saved.context;
        self.field = saved.field;
        self.advanced = saved.advanced;
        self.editing = saved.editing;
    }
    fn visible_fields(&self) -> Vec<usize> {
        self.adapters
            .get(self.selected)
            .map_or_else(Vec::new, |adapter| {
                adapter
                    .fields
                    .iter()
                    .enumerate()
                    .filter(|(_, field)| self.advanced || field.default.is_none())
                    .map(|(index, _)| index)
                    .collect()
            })
    }
    /// Mouse targets are generated only for the last rendered, visible controls.
    /// Activation is routed back through the same key handler as keyboard input.
    pub fn mouse_key(&mut self, event: MouseEvent) -> Option<KeyEvent> {
        match event.kind {
            MouseEventKind::ScrollDown => {
                return Some(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            }
            MouseEventKind::ScrollUp => {
                return Some(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
            }
            MouseEventKind::Down(MouseButton::Left) => {}
            _ => return None,
        }
        let point = ratatui::layout::Position::new(event.column, event.row);
        match self
            .hits
            .iter()
            .find(|(rect, _)| rect.contains(point))
            .map(|(_, hit)| *hit)?
        {
            Hit::Field(field) => {
                self.field = field;
                None
            }
            Hit::Adapter(at) => {
                self.selected = at;
                Some(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            }
            Hit::Action(at) => {
                self.action_cursor = at;
                Some(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            }
            Hit::Key(code, modifiers) => Some(KeyEvent::new(code, modifiers)),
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
            self.report_back_to_actions = self.action_report;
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
        self.hits.clear();
        if self.pending {
            if key.code == KeyCode::Esc || key.modifiers.contains(KeyModifiers::CONTROL) {
                *message = "Operation in progress; inputs retained. Wait for its bounded result; no action is retried.".into();
            }
            return false;
        }
        if self.discard {
            match key.code {
                KeyCode::Char('y') => {
                    *message = "Setup cancelled. Entered settings discarded; any completed certificate preparation remains on disk.".into();
                    return true;
                }
                KeyCode::Esc | KeyCode::Char('n') => self.discard = false,
                _ => {}
            }
            return false;
        }
        if (key.code == KeyCode::Char('x') || key.code == KeyCode::Char('c'))
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            self.discard = self.changed();
            return !self.discard;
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
                self.actions_open = self.report_back_to_actions;
            }
            return false;
        }
        if let Some(review) = &self.review {
            match key.code {
                KeyCode::Esc => {
                    self.review = None;
                    self.actions_open = self.action_review.take().is_some();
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
                                .map_err(|error| error.to_string())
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
            if self.editing && !self.component {
                self.discard = self.changed();
                return !self.discard;
            }
            if self.draft.is_some() {
                self.retain();
                return false;
            }
            self.discard = self.changed();
            return !self.discard;
        }
        if self.draft.is_some()
            && key.code == KeyCode::Char('a')
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            self.advanced = !self.advanced
                || self.adapters[self.selected]
                    .fields
                    .iter()
                    .all(|field| field.default.is_some());
            let visible = self.visible_fields();
            if !visible.contains(&self.field) {
                self.field = visible.first().copied().unwrap_or(0);
            }
            return false;
        }
        let visible = self.visible_fields();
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
                    if self.component
                        && !self.retained.is_empty()
                        && !self.retained.contains_key(&adapter.id)
                    {
                        self.result = Some(Err("Another settings owner has a retained draft. Resume that owner, or use Cancel to discard its session before choosing a different owner.".into()));
                        return false;
                    }
                    if let Some(saved) = self.retained.remove(&adapter.id) {
                        // Keep the original backend revision binding. Reopening the
                        // owner here would silently rebase stale edits.
                        self.resume(saved);
                        return false;
                    }
                    if self.component {
                        match io
                            .edit_component_settings(&adapter.id)
                            .and_then(Self::for_source)
                        {
                            Ok(form) => {
                                self.draft = form.draft;
                                self.original = form.original;
                                self.context = form.context;
                                self.immutable = form.immutable;
                                self.editing = true;
                                self.advanced = true;
                                self.field = 0;
                                self.result = form.result;
                            }
                            Err(error) => self.result = Some(Err(error)),
                        }
                        return false;
                    }
                    match adapter.initial_draft() {
                        Ok(draft) => {
                            self.original = Some(Box::new(draft.clone()));
                            self.draft = Some(draft);
                            self.advanced =
                                adapter.fields.iter().all(|field| field.default.is_some());
                        }
                        Err(error) => self.result = Some(Err(error.into())),
                    }
                    self.field = self.visible_fields().first().copied().unwrap_or(0);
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
                self.report_back_to_actions = false;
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
            KeyCode::Tab | KeyCode::Down | KeyCode::BackTab | KeyCode::Up => {
                if !visible.is_empty() {
                    let at = visible
                        .iter()
                        .position(|index| *index == self.field)
                        .unwrap_or(0);
                    let next = if matches!(key.code, KeyCode::BackTab | KeyCode::Up) {
                        at.checked_sub(1).unwrap_or(visible.len() - 1)
                    } else {
                        (at + 1) % visible.len()
                    };
                    self.field = visible[next];
                }
            }
            KeyCode::Enter => {
                let result = adapter
                    .validate_draft_details(draft)
                    .map_err(|error| error.to_string())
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
    /// Shared themed forms and explicit progress, never raw JSON.
    pub fn render(&mut self, frame: &mut Frame, area: Rect, t: Theme) {
        self.hits.clear();
        let compact = self.review.is_some() || self.discard;
        let area = if compact {
            let text = if let Some(review) = &self.review {
                let mut lines = vec![Line::from(review.report.summary.as_str())];
                for (label, value) in &review.report.details {
                    lines.push(Line::from(label.as_str()));
                    lines.extend(value.lines().map(Line::from));
                    lines.push(Line::from(""));
                }
                ratatui::text::Text::from(lines)
            } else {
                ratatui::text::Text::from(
                    "Discard entered settings?\nBack keeps all inputs. Completed certificate actions are not undone.",
                )
            };
            let card = crate::presentation::card(
                area,
                "Review",
                &text,
                "[y] Confirm   [Esc] Keep editing",
            );
            let height = crate::presentation::content_rows(&text, card.width.saturating_sub(4))
                .saturating_add(1 + 2 + 3 + 2)
                .min(area.height.saturating_sub(2));
            let card = crate::workspace_render::centered(area, card.width, height);
            frame.render_widget(ratatui::widgets::Clear, card);
            card
        } else {
            area
        };
        // Geometry follows content: bordered one-line heading, two help lines,
        // two action rows plus keyboard help. One blank row separates fields.
        let heading_rows = if compact { 1 } else { 1 + 2 };
        let help_rows = if compact { 2 } else { 3 + 2 };
        let action_rows = 2 + 1;
        let sections = Layout::vertical([
            Constraint::Length(heading_rows),
            Constraint::Min(0),
            Constraint::Length(help_rows),
            Constraint::Length(action_rows),
        ])
        .split(area);
        let stage = if self.discard {
            "Cancel setup?"
        } else if self.review.is_some() {
            "Review"
        } else if self.pending {
            if self.working_action {
                "Preparing…"
            } else {
                "Testing…"
            }
        } else if self.action_report {
            "Preparation / details"
        } else if self.actions_open {
            "Prepare security"
        } else if self.draft.is_some() {
            if self.advanced {
                "All settings"
            } else {
                "Basic settings"
            }
        } else if self.component {
            "Choose owner"
        } else {
            "Choose adapter"
        };
        let title = if self.component {
            "Component settings"
        } else if self.context.is_some() {
            "Edit source"
        } else if self.editing {
            "Edit connection"
        } else {
            "Add connection"
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("{title}  /  "), t.heading()),
                Span::styled(stage, t.accent()),
            ]))
            .block(panel(" Connection setup ", t).padding(Padding::horizontal(1))),
            sections[0],
        );
        let report = self
            .review
            .as_ref()
            .map(|review| &review.report)
            .or_else(|| {
                if self.action_report {
                    self.result.as_ref().and_then(|result| result.as_ref().ok())
                } else {
                    None
                }
            });
        if self.discard {
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled("Discard entered settings?", t.warning()),
                    Line::from(""),
                    Line::from("Back keeps your inputs. Only Discard ends this setup session."),
                    Line::from(
                        "Completed certificate actions remain on disk; they are not undone.",
                    ),
                ])
                .wrap(Wrap { trim: false })
                .block(crate::presentation::panel(
                    "Confirm cancellation",
                    t,
                    true,
                )),
                sections[1],
            );
        } else if let Some(report) = report {
            let lines = report
                .details
                .iter()
                .flat_map(|(label, value)| {
                    std::iter::once(Line::styled(label, t.heading()))
                        .chain(value.lines().map(Line::from))
                        .chain(std::iter::once(Line::from("")))
                })
                .collect::<Vec<_>>();
            frame.render_widget(
                Paragraph::new(lines)
                    .wrap(Wrap { trim: false })
                    .scroll((self.report_scroll, 0))
                    .block(crate::presentation::panel(&report.summary, t, true)),
                sections[1],
            );
        } else if self.actions_open {
            let rows = self
                .adapters
                .get(self.selected)
                .into_iter()
                .flat_map(|adapter| adapter.actions.iter())
                .map(|action| Row::new([action.label.as_str()]).bottom_margin(1));
            let block = crate::presentation::panel("Choose a preparation action", t, true);
            let inner = block.inner(sections[1]);
            let mut state = TableState::default().with_selected(Some(self.action_cursor));
            frame.render_stateful_widget(
                Table::new(rows, [Constraint::Fill(1)])
                    .row_highlight_style(t.selection())
                    .block(block),
                sections[1],
                &mut state,
            );
            for index in state.offset()..self.adapters[self.selected].actions.len() {
                let row = (index - state.offset()).saturating_mul(2);
                if row >= usize::from(inner.height) {
                    break;
                }
                self.hits.push((
                    Rect::new(inner.x, inner.y + row as u16, inner.width, 1),
                    Hit::Action(index),
                ));
            }
        } else if let Some(draft) = &self.draft {
            if let Some(adapter) = self.adapters.get(self.selected) {
                let visible = self.visible_fields();
                let rows = visible.iter().map(|index| {
                    let field = &adapter.fields[*index];
                    let unit = match &field.kind {
                        kyubi_adapter_contract::connection_setup::SetupValueKind::Unsigned {
                            unit,
                            ..
                        }
                        | kyubi_adapter_contract::connection_setup::SetupValueKind::Decimal {
                            unit,
                            ..
                        } if !unit.is_empty() => {
                            format!(" ({unit})")
                        }
                        _ => String::new(),
                    };
                    let label = format!(
                        "{}{unit}{}",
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
                    Row::new(vec![
                        ratatui::widgets::Cell::new(label).style(if *index == self.field {
                            ratatui::style::Style::default()
                        } else {
                            t.dim()
                        }),
                        ratatui::widgets::Cell::new(field.display_value(value)),
                    ])
                    .bottom_margin(1)
                });
                let block = crate::presentation::panel(&adapter.label, t, true);
                let inner = block.inner(sections[1]);
                let focused = visible.iter().position(|index| *index == self.field);
                let mut state = TableState::default().with_selected(focused);
                frame.render_stateful_widget(
                    Table::new(rows, [Constraint::Fill(1), Constraint::Fill(1)])
                        .row_highlight_style(t.selection())
                        .block(block),
                    sections[1],
                    &mut state,
                );
                for (position, index) in visible.iter().enumerate().skip(state.offset()) {
                    let row = (position - state.offset()).saturating_mul(2);
                    if row >= usize::from(inner.height) {
                        break;
                    }
                    self.hits.push((
                        Rect::new(inner.x, inner.y + row as u16, inner.width, 1),
                        Hit::Field(*index),
                    ));
                }
            }
        } else {
            let rows = self.adapters.iter().map(|adapter| {
                Row::new([adapter.label.as_str(), adapter.description.as_str()]).bottom_margin(1)
            });
            let block = crate::presentation::panel(
                if self.component {
                    " Configuration owners "
                } else {
                    " Installed adapters | choose how to connect "
                },
                t,
                true,
            )
            .padding(Padding::horizontal(1));
            let inner = block.inner(sections[1]);
            let mut state = TableState::default().with_selected(Some(self.selected));
            frame.render_stateful_widget(
                Table::new(rows, [Constraint::Fill(1), Constraint::Fill(1)])
                    .row_highlight_style(t.selection())
                    .block(block),
                sections[1],
                &mut state,
            );
            for index in state.offset()..self.adapters.len() {
                let row = (index - state.offset()).saturating_mul(2);
                if row >= usize::from(inner.height) {
                    break;
                }
                self.hits.push((
                    Rect::new(inner.x, inner.y + row as u16, inner.width, 1),
                    Hit::Adapter(index),
                ));
            }
        }
        let mut lines = Vec::new();
        if self.pending {
            lines.push(Line::styled(
                if self.working_action {
                    "Applying the approved local action…"
                } else {
                    "Testing connection…"
                },
                t.warning(),
            ));
            lines.push(Line::from(
                "Inputs retained. Wait for the bounded operation; no automatic retry.",
            ));
        } else if self.discard {
            lines.push(Line::from("Keep editing preserves every entered value."));
        } else if self.review.is_some() {
            lines.push(Line::from(
                "Review all details before confirming this exact action.",
            ));
            lines.push(Line::from("Back changes nothing. Confirmation is separate from collection or runtime activation."));
        } else if let Some(result) = &self.result {
            match result {
                Ok(report) => {
                    lines.push(Line::styled(&report.summary, t.success()));
                    if self.action_report {
                        lines.push(Line::from(if self.report_back_to_actions {
                            "Esc Back to preparation; then Esc returns to your settings."
                        } else {
                            "Esc Back returns to your settings and keeps entered values."
                        }));
                    } else {
                        lines.extend(report.details.iter().flat_map(|(label, value)| {
                            format!("{label}: {value}")
                                .lines()
                                .map(|line| Line::from(line.to_owned()))
                                .collect::<Vec<_>>()
                        }));
                    }
                }
                Err(error) => lines.push(Line::styled(error, t.failure())),
            }
        } else if let Some(adapter) = self.adapters.get(self.selected) {
            if self.actions_open {
                lines.push(Line::from(
                    "Client identity and server trust are separate reviewed actions.",
                ));
                lines.push(Line::from("Prepare identity, return to settings and Test before reviewing a server certificate."));
            } else if self.draft.is_some() {
                let field = &adapter.fields[self.field];
                lines.push(Line::from(field.help.as_str()));
                lines.push(Line::styled(field.constraints(), t.dim()));
            } else {
                lines.push(Line::from(adapter.description.as_str()));
                if self.retained.contains_key(&adapter.id) {
                    lines.push(Line::styled(
                        "Resume entered settings. Nothing has been activated.",
                        t.accent(),
                    ));
                }
            }
        } else {
            lines.push(Line::from(
                "No installed adapters provide connection setup.",
            ));
        }
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel(" Guidance / status ", t).padding(Padding::horizontal(1))),
            sections[2],
        );
        self.render_actions(frame, sections[3], t);
    }
    fn render_actions(&mut self, frame: &mut Frame, area: Rect, t: Theme) {
        let plain = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        let mut actions: Vec<(String, KeyCode, KeyModifiers)> = Vec::new();
        let hint = if self.pending {
            "Operation in progress | inputs retained"
        } else if self.discard {
            actions.push(("[Keep editing Esc]".into(), KeyCode::Esc, plain));
            actions.push(("[Discard y]".into(), KeyCode::Char('y'), plain));
            "Nothing is discarded until you confirm"
        } else if self.review.is_some() {
            actions.push(("[y] Confirm".into(), KeyCode::Char('y'), plain));
            actions.push(("[Esc] Keep editing".into(), KeyCode::Esc, plain));
            "Up/Down / PgDn scroll | confirm only after reviewing"
        } else if self.action_report {
            actions.push(("[Esc] Keep editing".into(), KeyCode::Esc, plain));
            "Up/Down / PgDn scroll | complete paths remain accessible"
        } else if self.actions_open || self.draft.is_none() {
            actions.push(("[Choose Enter]".into(), KeyCode::Enter, plain));
            actions.push(("[Esc] Keep editing".into(), KeyCode::Esc, plain));
            actions.push(("[Cancel Ctrl+X]".into(), KeyCode::Char('x'), ctrl));
            "Up/Down select | click a row to open"
        } else {
            actions.push((
                (if self.component {
                    "[Check Enter]"
                } else {
                    "[Test Enter]"
                })
                .into(),
                KeyCode::Enter,
                plain,
            ));
            if self
                .adapters
                .get(self.selected)
                .is_some_and(|adapter| !adapter.actions.is_empty())
            {
                actions.push(("[Prepare Ctrl+P]".into(), KeyCode::Char('p'), ctrl));
            }
            actions.push(("[Review Ctrl+R]".into(), KeyCode::Char('r'), ctrl));
            if let Some(adapter) = self.adapters.get(self.selected) {
                let count = adapter
                    .fields
                    .iter()
                    .filter(|field| field.default.is_some())
                    .count();
                let changed = self.draft.as_ref().map_or(0, |draft| {
                    adapter
                        .fields
                        .iter()
                        .filter(|field| {
                            field
                                .default
                                .as_ref()
                                .is_some_and(|value| draft.values.get(&field.id) != Some(value))
                        })
                        .count()
                });
                if count > 0 {
                    actions.push((
                        format!("[Advanced {count} / {changed} changed Ctrl+A]"),
                        KeyCode::Char('a'),
                        ctrl,
                    ));
                }
            }
            actions.push(("[Esc] Keep editing".into(), KeyCode::Esc, plain));
            actions.push(("[Cancel Ctrl+X]".into(), KeyCode::Char('x'), ctrl));
            "Tab field | Left/Right choice | Ctrl+D full help | Back keeps inputs"
        };
        let mut x = area.x;
        let mut y = area.y;
        // Each label is an ASCII action token; one cell separates adjacent tokens.
        for (label, code, modifiers) in actions {
            let width = u16::try_from(label.len())
                .unwrap_or(u16::MAX)
                .min(area.width);
            if x.saturating_add(width) > area.right() {
                x = area.x;
                y = y.saturating_add(1);
            }
            if y >= area.bottom().saturating_sub(1) {
                break;
            }
            let rect = Rect::new(x, y, width, 1);
            let style = match code {
                KeyCode::Char('y') if self.discard => t.failure(),
                KeyCode::Char('y') | KeyCode::Enter => t.success(),
                KeyCode::Char('r') if modifiers == KeyModifiers::CONTROL => t.warning(),
                KeyCode::Esc => t.dim(),
                _ => t.accent(),
            };
            frame.render_widget(Paragraph::new(label).style(style), rect);
            self.hits.push((rect, Hit::Key(code, modifiers)));
            x = x.saturating_add(width).saturating_add(1);
        }
        if area.height > 0 {
            frame.render_widget(
                Paragraph::new(hint).style(t.dim()),
                Rect::new(area.x, area.bottom() - 1, area.width, 1),
            );
        }
    }
}
