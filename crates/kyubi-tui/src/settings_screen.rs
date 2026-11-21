//! Numeric policy editor. Storage and validation remain behind WorkspaceIo.
use crate::{theme::Theme, workspace_render::panel};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_adapter_contract::configuration::{SettingsEdit, SettingsView};
use kyubi_context::ports::WorkspaceIo;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    widgets::{List, ListItem, ListState, Paragraph, Wrap},
};

/// Numeric policy selection, entry and explicit save review.
#[derive(Debug, Clone)]
pub struct SettingsScreen {
    view: Option<SettingsView>,
    cursor: usize,
    input: Option<String>,
    review: Option<u64>,
    pending: bool,
    message: String,
}
impl SettingsScreen {
    pub(crate) fn new(io: &mut dyn WorkspaceIo) -> Self {
        let result = io.start_settings(None);
        Self {
            view: None,
            cursor: 0,
            input: None,
            review: None,
            pending: result.is_ok(),
            message: result.err().unwrap_or_else(|| "Loading settings...".into()),
        }
    }
    pub(crate) fn poll(&mut self, io: &mut dyn WorkspaceIo) -> bool {
        let Some(result) = io.poll_settings() else {
            return false;
        };
        self.pending = false;
        let saved = self.review.is_some();
        match result {
            Ok(view) => {
                self.view = Some(view);
                self.input = None;
                self.review = None;
                self.message = format!(
                    "{}. Runtime/supervision/storage/ingress/publishing/admission: restart collector. Gateway: restart gateway. UI/presentation/inspection: reopen terminal (next CLI read uses latest). Security: next preparation. Repository: next transaction.",
                    if saved {
                        "Desired settings saved"
                    } else {
                        "Desired settings loaded"
                    }
                );
            }
            Err(error) => {
                self.message = format!("Not saved: {error}. R reloads for review.");
                self.review = None;
                self.input = None;
            }
        }
        true
    }
    pub(crate) fn key(&mut self, key: KeyEvent, io: &mut dyn WorkspaceIo) -> bool {
        if self.pending {
            return false;
        }
        if key.code == KeyCode::Esc {
            if self.review.take().is_some() {
                return false;
            }
            if self.input.take().is_some() {
                return false;
            }
            return true;
        }
        if let Some(value) = self.review {
            if key.code == KeyCode::Char('s')
                && key.modifiers.contains(KeyModifiers::CONTROL)
                && let Some(view) = &self.view
                && let Some(field) = view.fields.get(self.cursor)
            {
                match io.start_settings(Some(SettingsEdit {
                    expected: view.revision,
                    name: field.name.clone(),
                    value,
                })) {
                    Ok(()) => {
                        self.pending = true;
                        self.message = "Saving reviewed setting... Please wait.".into();
                    }
                    Err(error) => self.message = error,
                }
            }
            return false;
        }
        let zero_allowed = self
            .view
            .as_ref()
            .and_then(|v| v.fields.get(self.cursor))
            .is_some_and(|f| f.zero_allowed);
        if let Some(input) = &mut self.input {
            match key.code {
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(c)
                    if c.is_ascii_digit() && input.len() < u64::MAX.to_string().len() =>
                {
                    input.push(c)
                }
                KeyCode::Enter => match input.parse::<u64>() {
                    Ok(value) if value > 0 || zero_allowed => {
                        self.review = Some(value);
                        self.message = "Review before -> after. Ctrl+S saves; Esc cancels.".into();
                    }
                    _ => {
                        self.message = if zero_allowed {
                            "Enter a non-negative integer; Esc cancels."
                        } else {
                            "Enter a positive integer; Esc cancels."
                        }
                        .into()
                    }
                },
                _ => {}
            }
            return false;
        }
        match key.code {
            KeyCode::Char('r' | 'R') => *self = Self::new(io),
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down => {
                self.cursor = self.cursor.saturating_add(1).min(
                    self.view
                        .as_ref()
                        .map_or(0, |v| v.fields.len().saturating_sub(1)),
                )
            }
            KeyCode::Enter if self.view.as_ref().is_some_and(|v| !v.fields.is_empty()) => {
                self.input = Some(String::new());
                self.message = "Enter replacement, then Enter to review. Units: _ms milliseconds; _bytes bytes; otherwise counts/days/seconds as named.".into();
            }
            _ => {}
        }
        false
    }
    pub(crate) fn render(&self, frame: &mut Frame, area: Rect, t: Theme) {
        let sections = Layout::vertical([
            Constraint::Length(5),
            Constraint::Min(1),
            Constraint::Length(7),
        ])
        .split(area);
        let revision = self
            .view
            .as_ref()
            .map_or_else(|| "Not loaded".into(), |v| v.revision.to_string());
        frame.render_widget(
            Paragraph::new(format!(
                "Desired revision: {revision}\nUp/Down select | Enter edit | R reload | Esc back"
            ))
            .wrap(Wrap { trim: false })
            .block(panel("Configuration settings - F1 / Ctrl+G", t)),
            sections[0],
        );
        let rows: Vec<ListItem<'_>> = self
            .view
            .as_ref()
            .map(|v| {
                v.fields
                    .iter()
                    .enumerate()
                    .map(|(index, f)| {
                        ListItem::new(ratatui::text::Line::from(vec![
                            ratatui::text::Span::styled(
                                format!("{}    ", f.name.replace('_', " ")),
                                if index == self.cursor {
                                    ratatui::style::Style::default()
                                } else {
                                    t.dim()
                                },
                            ),
                            ratatui::text::Span::raw(f.value.to_string()),
                        ]))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut state = ListState::default().with_selected(Some(self.cursor));
        frame.render_stateful_widget(
            List::new(rows)
                .highlight_style(t.selection())
                .highlight_symbol("> ")
                .block(crate::presentation::panel(
                    "Setting / current value",
                    t,
                    self.review.is_none(),
                )),
            sections[1],
            &mut state,
        );
        let change = self
            .view
            .as_ref()
            .and_then(|v| v.fields.get(self.cursor))
            .map(|f| {
                if let Some(next) = self.review {
                    format!(
                        "{}: {} -> {}\nCtrl+S save reviewed change | Esc cancel",
                        f.name, f.value, next
                    )
                } else if let Some(input) = &self.input {
                    format!("{}: {} -> {}_", f.name, f.value, input)
                } else {
                    f.name.clone()
                }
            })
            .unwrap_or_default();
        frame.render_widget(
            Paragraph::new(format!("{}\n{}", self.message, change))
                .wrap(Wrap { trim: false })
                .block(panel(
                    if self.pending {
                        "Working..."
                    } else {
                        "Review / result"
                    },
                    t,
                )),
            sections[2],
        );
        if self.review.is_some() {
            let text = ratatui::text::Text::from(format!("{change}\n{}", self.message));
            let actions = "[Ctrl+S] Save   [Esc] Keep editing";
            let target = crate::presentation::card(area, "Review runtime setting", &text, actions);
            frame.render_widget(ratatui::widgets::Clear, target);
            frame.render_widget(
                Paragraph::new(text).wrap(Wrap { trim: false }).block(
                    crate::presentation::panel("Review runtime setting", t, true)
                        .title_bottom(ratatui::text::Line::styled(actions, t.success())),
                ),
                target,
            );
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/workspace_fake.rs"]
mod fake;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_adapter_contract::configuration::SettingField;
    use std::sync::{Arc, Mutex};
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    #[test]
    fn loading_review_save_failure_and_recovery_at_both_sizes() {
        let state = Arc::new(Mutex::new(fake::State::default()));
        let mut io = fake::Fake {
            state: state.clone(),
            initial: None,
        };
        let mut screen = SettingsScreen::new(&mut io);
        assert!(!screen.key(key(KeyCode::Esc), &mut io));
        let view = SettingsView {
            revision: "11".repeat(32).parse().unwrap(),
            fields: vec![SettingField {
                name: "ui.freshness_ms".into(),
                value: 5000,
                zero_allowed: false,
            }],
        };
        state.lock().unwrap().settings_result = Some(Ok(view.clone()));
        assert!(screen.poll(&mut io));
        screen.key(key(KeyCode::Enter), &mut io);
        screen.key(key(KeyCode::Char('0')), &mut io);
        screen.key(key(KeyCode::Enter), &mut io);
        assert!(screen.review.is_none());
        screen.key(key(KeyCode::Backspace), &mut io);
        for c in "750".chars() {
            screen.key(key(KeyCode::Char(c)), &mut io);
        }
        screen.key(key(KeyCode::Enter), &mut io);
        assert!(state.lock().unwrap().settings_edit.is_none());
        for (width, height) in [(80, 24), (160, 50)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|f| screen.render(f, f.area(), Theme::new(false, true)))
                .unwrap();
            let text = crate::render::plain_text(terminal.backend().buffer());
            assert!(text.contains("5000 -> 750"));
            assert!(text.contains("Up/Down select"));
            assert!(text.contains("Ctrl+S save reviewed change"));
        }
        screen.key(
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
            &mut io,
        );
        let edit = state.lock().unwrap().settings_edit.clone().unwrap();
        assert_eq!(edit.expected, view.revision);
        assert_eq!(edit.name, "ui.freshness_ms");
        assert_eq!(edit.value, 750);
        assert!(!screen.key(key(KeyCode::Esc), &mut io));
        state.lock().unwrap().settings_result = Some(Err("Configuration changed".into()));
        screen.poll(&mut io);
        assert!(screen.message.contains("Not saved"));
        screen.key(key(KeyCode::Char('R')), &mut io);
        state.lock().unwrap().settings_result = Some(Ok(view));
        screen.poll(&mut io);
        assert!(screen.key(key(KeyCode::Esc), &mut io));
    }
    #[test]
    fn zero_is_reviewable_only_when_declared_by_the_policy_validator() {
        let state = Arc::new(Mutex::new(fake::State::default()));
        let mut io = fake::Fake {
            state: state.clone(),
            initial: None,
        };
        let mut screen = SettingsScreen::new(&mut io);
        state.lock().unwrap().settings_result = Some(Ok(SettingsView {
            revision: "11".repeat(32).parse().unwrap(),
            fields: vec![SettingField {
                name: "planning.skew_margin_ms".into(),
                value: 5000,
                zero_allowed: true,
            }],
        }));
        screen.poll(&mut io);
        screen.key(key(KeyCode::Enter), &mut io);
        screen.key(key(KeyCode::Char('0')), &mut io);
        screen.key(key(KeyCode::Enter), &mut io);
        assert_eq!(screen.review, Some(0));
        assert!(state.lock().unwrap().settings_edit.is_none());
        screen.key(
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
            &mut io,
        );
        assert_eq!(
            state.lock().unwrap().settings_edit.as_ref().unwrap().value,
            0
        );
    }
}
