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
    field: usize,
    pending: bool,
    tested: bool,
    result: Option<Result<SetupReport, String>>,
    review: Option<SetupReview>,
    configured: bool,
}
impl SetupScreen {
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
        }
    }
    /// Poll only the setup worker; terminal input never performs network I/O.
    pub fn poll(&mut self, io: &mut dyn WorkspaceIo) -> bool {
        if self.pending
            && let Some(result) = io.poll_setup_test()
        {
            self.pending = false;
            self.tested = result.is_ok();
            self.result = Some(result);
            return true;
        }
        false
    }
    /// Distinguish successful configuration from simply leaving the form.
    pub fn did_configure(&self) -> bool {
        self.configured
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
        if let Some(review) = &self.review {
            match key.code {
                KeyCode::Esc => self.review = None,
                KeyCode::Char('y') => {
                    if let Some(draft) = &self.draft {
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
        if key.code == KeyCode::Esc {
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
                    self.draft = Some(SetupDraft {
                        adapter: adapter.id.clone(),
                        values: adapter
                            .fields
                            .iter()
                            .map(|field| (field.id.clone(), String::new()))
                            .collect(),
                    });
                    self.field = 0;
                }
                _ => {}
            }
            return false;
        };
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.field = (self.field + 1) % adapter.fields.len(),
            KeyCode::BackTab | KeyCode::Up => {
                self.field = self
                    .field
                    .checked_sub(1)
                    .unwrap_or(adapter.fields.len() - 1)
            }
            KeyCode::Enter => {
                let result = adapter
                    .validate_draft(draft)
                    .map_err(str::to_owned)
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
                        Ok(review) => self.review = Some(review),
                        Err(error) => self.result = Some(Err(error)),
                    }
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
        ])
        .split(area);
        let stage = if self.review.is_some() {
            "Review"
        } else if self.pending {
            "Testing…"
        } else if self.draft.is_some() {
            "Settings"
        } else {
            "Choose adapter"
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Add connection  ", t.heading()),
                Span::styled(stage, t.accent()),
            ]))
            .block(panel(" Connection setup ", t)),
            sections[0],
        );
        if let Some(review) = &self.review {
            let rows = review
                .report
                .details
                .iter()
                .map(|(label, value)| Row::new([label.as_str(), value.as_str()]));
            frame.render_widget(
                Table::new(
                    rows,
                    [Constraint::Percentage(30), Constraint::Percentage(70)],
                )
                .block(panel(&review.report.summary, t)),
                sections[1],
            );
        } else if let Some(draft) = &self.draft {
            if let Some(adapter) = self.adapters.get(self.selected) {
                let rows = adapter.fields.iter().enumerate().map(|(index, field)| {
                    let label =
                        format!("{}{}", field.label, if field.required { " *" } else { "" });
                    let value = draft.values.get(&field.id).map_or("", String::as_str);
                    let row = Row::new(vec![label, value.to_owned()]);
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
                .block(panel(" Installed adapters ", t)),
                sections[1],
                &mut TableState::default().with_selected(Some(self.selected)),
            );
        }
        let mut lines = Vec::new();
        if self.pending {
            lines.push(Line::styled(
                    "Testing connection… Esc leaves the form; the bounded test finishes in the background.",
                t.warning(),
            ));
        } else if let Some(result) = &self.result {
            match result {
                Ok(report) => {
                    lines.push(Line::styled(&report.summary, t.success()));
                    lines.extend(
                        report
                            .details
                            .iter()
                            .map(|(label, value)| Line::from(format!("{label}: {value}"))),
                    );
                }
                Err(error) => lines.push(Line::styled(error, t.failure())),
            }
        } else if let Some(adapter) = self.adapters.get(self.selected) {
            if self.draft.is_some() {
                lines.push(Line::from(adapter.fields[self.field].help.as_str()));
            } else {
                lines.push(Line::from(adapter.description.as_str()));
            }
        } else {
            lines.push(Line::from(
                "No installed adapters provide connection setup.",
            ));
        }
        lines.push(Line::styled(
            if self.review.is_some() {
                "y Confirm reviewed configuration | Esc Back"
            } else if self.draft.is_some() {
                "Tab Field | Enter Test | Ctrl+R Review | Esc Back"
            } else {
                "↑↓ Select adapter | Enter Configure | Esc Back"
            },
            t.accent(),
        ));
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel(" Status / actions ", t)),
            sections[2],
        );
    }
}
