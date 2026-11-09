//! Bounded searchable contextual help; consumes keys only while explicitly open.
use crate::{presentation, shell::Tab, theme::Theme};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    text::{Line, Text},
    widgets::{Clear, Paragraph, Wrap},
};

pub(crate) fn actions(tab: Tab, tree: bool, linked: bool) -> &'static [&'static str] {
    match tab {
        Tab::Configure if tree => &[
            "Shift+A  Add connection",
            "Enter  Browse selected connection",
            "Tab  Focus signals",
            "Shift+P  Component settings, including appearance",
            "Ctrl+G  Runtime settings",
            "Shift+S  Storage paths",
            "r  Refresh selected connection",
            "q  Guarded quit",
        ],
        Tab::Configure => &[
            "Enter / e  Edit signal meaning",
            "Tab  Focus connections",
            "Space  Toggle selected signal",
            "*  Select visible signals or clear them when all selected",
            "c  Clear selection",
            "b  Selected-signal actions",
            "/  Search signals",
            "a  Review whole workspace",
            "s  Save draft (does not activate)",
            "y / n / u  Mapping Yes / No / Not sure",
            "Ctrl+E  Source settings",
            "q  Guarded quit",
        ],
        Tab::Operate => &[
            "Tab  Switch sources / publishers",
            "j/k or arrows  Select connection",
            "Enter / i  Details",
            "Esc  Close details",
            "q  Quit; collector keeps running",
            "Fresh describes sample age, not a process liveness check",
            "Trend gaps mean no usable sample, not zero traffic",
        ],
        Tab::Inspect | Tab::Business => &[
            "j/k or arrows  Select record",
            "Enter / i  Open details",
            "PgDn / PgUp  Next / previous page",
            "Left/Right  Raw / mapping / write log",
            "w  Work orders",
            "/  Filter records",
            "r  Refresh",
            "f  Follow new evidence",
            "[ / ]  Select evidence link",
            "l  Open selected link",
            "Esc  Close details",
            "q  Guarded quit",
            "Read-only original evidence; no device write or command approval",
        ],
        Tab::Model => &[
            "j/k or arrows  Select equipment",
            "Enter  Open class",
            "PgDn / PgUp  Scroll details",
            "r  Refresh model",
            "Esc  Back",
        ],
        Tab::Ontology if linked => &[
            "Esc  back to equipment",
            "j/k or arrows  Select class",
            "PgDn / PgUp  Scroll details",
            "r  Refresh ontology",
        ],
        Tab::Ontology => &[
            "j/k or arrows  Select class",
            "PgDn / PgUp  Scroll details",
            "r  Refresh ontology",
            "Esc  Back",
        ],
    }
}
pub(crate) fn hint(tab: Tab, tree: bool, linked: bool, width: usize, utf8: bool) -> String {
    use unicode_width::UnicodeWidthStr;
    let separator = if utf8 { " · " } else { " | " };
    let help = "? help";
    let mut text = String::new();
    for row in actions(tab, tree, linked) {
        let row = row.replace("  ", " ");
        let next = if text.is_empty() {
            row
        } else {
            format!("{text}{separator}{row}")
        };
        if next
            .width()
            .saturating_add(separator.width())
            .saturating_add(help.width())
            > width
        {
            break;
        }
        text = next;
    }
    if text.is_empty() {
        help.into()
    } else {
        format!("{text}{separator}{help}")
    }
}
pub(crate) struct Help {
    query: String,
    scroll: u16,
    rows: Vec<String>,
}
impl Help {
    pub(crate) fn new(tab: Tab, tree: bool, linked: bool) -> Self {
        Self {
            query: String::new(),
            scroll: 0,
            rows: actions(tab, tree, linked)
                .iter()
                .map(|row| (*row).to_owned())
                .collect(),
        }
    }
    pub(crate) fn from_rows(rows: Vec<String>) -> Self {
        Self {
            query: String::new(),
            scroll: 0,
            rows,
        }
    }
    pub(crate) fn key(&mut self, key: KeyEvent, limit: usize) -> bool {
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Down | KeyCode::PageDown => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Up | KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::Backspace => {
                self.query.pop();
                self.scroll = 0;
            }
            KeyCode::Char(ch)
                if !ch.is_control() && self.query.len().saturating_add(ch.len_utf8()) <= limit =>
            {
                self.query.push(ch);
                self.scroll = 0;
            }
            _ => {}
        }
        false
    }
    pub(crate) fn render(&self, frame: &mut Frame, theme: Theme) {
        let query = self.query.to_lowercase();
        let mut lines = vec![
            Line::styled(format!("Search help: {}", self.query), theme.heading()),
            Line::raw(""),
        ];
        lines.extend(
            self.rows
                .iter()
                .filter(|line| line.to_lowercase().contains(&query))
                .map(|line| Line::raw(line.as_str())),
        );
        if lines.len() == 2 {
            lines.push(Line::styled(
                "No matching actions. Backspace changes the search.",
                theme.dim(),
            ));
        }
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            "Type to search · Up/Down scroll · Esc back",
            theme.dim(),
        ));
        let text = Text::from(lines);
        let area = presentation::card(frame.area(), "Context help", &text, "Esc back");
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(text)
                .block(presentation::panel("Context help", theme, true))
                .wrap(Wrap { trim: false })
                .scroll((self.scroll, 0)),
            area,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    #[test]
    fn help_search_is_bounded_and_escape_restores_owner() {
        let mut help = Help::new(Tab::Configure, true, false);
        for _ in 0..10 {
            help.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE), 3);
        }
        assert_eq!(help.query, "aaa");
        assert!(help.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), 3));
    }
}
