//! Shared terminal surfaces and content-sized cards; no application policy or I/O.
use crate::theme::Theme;
use ratatui::text::Span;
use ratatui::{
    layout::Rect,
    text::{Line, Text},
    widgets::{Block, Borders, Padding},
};
use unicode_width::UnicodeWidthStr;

/// Present an already-labelled detail without changing the original value.
pub(crate) fn detail(text: &str, theme: Theme) -> Line<'static> {
    if let Some((label, value)) = text.split_once(": ") {
        Line::from(vec![
            Span::styled(format!("{label}: "), theme.dim()),
            Span::styled(value.to_owned(), theme.surface()),
        ])
    } else {
        Line::styled(text.to_owned(), theme.surface())
    }
}

/// Whitespace is the default boundary; only the keyboard owner is framed.
pub(crate) fn panel<'a>(title: &'a str, theme: Theme, focused: bool) -> Block<'a> {
    let focused = focused && theme.focus_enabled;
    Block::default()
        .title(title)
        .style(theme.surface())
        .title_style(theme.heading())
        .padding(Padding::horizontal(1))
        .borders(if focused { Borders::ALL } else { Borders::TOP })
        .border_set(theme.borders())
        .border_style(if focused { theme.accent() } else { theme.dim() })
}

/// Measure wrapped words using the same cell widths as terminal layout.
pub(crate) fn content_rows(text: &Text<'_>, width: u16) -> u16 {
    let width = usize::from(width.max(1));
    let mut rows: usize = 0;
    for line in &text.lines {
        let value = line.to_string();
        let mut used: usize = 0;
        rows = rows.saturating_add(1);
        for word in value.split_inclusive(char::is_whitespace) {
            let cells = word.width();
            if used > 0 && used.saturating_add(cells) > width {
                rows = rows.saturating_add(1);
                used = 0;
            }
            rows = rows.saturating_add((cells.saturating_sub(1)) / width);
            used = if cells == 0 {
                used
            } else {
                (used + cells).saturating_sub(1) % width + 1
            };
        }
    }
    u16::try_from(rows).unwrap_or(u16::MAX)
}

/// Center a card around its content, bounded by the terminal rather than a fixed height.
pub(crate) fn card(area: Rect, title: &str, text: &Text<'_>, actions: &str) -> Rect {
    let width = text
        .lines
        .iter()
        .map(Line::width)
        .chain([title.width(), actions.width()])
        .max()
        .unwrap_or_default()
        .saturating_add(4);
    let width = u16::try_from(width)
        .unwrap_or(u16::MAX)
        .min(area.width.saturating_sub(2));
    let height = content_rows(text, width.saturating_sub(4))
        .saturating_add(4)
        .min(area.height.saturating_sub(2));
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_cards_fit_content_and_long_cards_stay_inside_terminal() {
        let area = Rect::new(0, 0, 160, 50);
        let short = card(
            area,
            "Review",
            &Text::raw("One change"),
            "[y] Apply [Esc] Keep editing",
        );
        assert!(short.height < area.height / 2);
        assert!(short.width < area.width);
        let long = card(
            Rect::new(0, 0, 80, 24),
            "Review",
            &Text::raw("x".repeat(10_000)),
            "[Esc] Back",
        );
        assert!(long.height <= 22 && long.width <= 78);
    }
}
