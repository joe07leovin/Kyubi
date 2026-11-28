//! Shared-field form presentation, with one clear preview action.
use crate::{
    bulk_form::BulkForm, theme::Theme, workspace::WorkspaceApp, workspace_render::centered,
};
use kyubi_context::mapping_workspace::{FieldEdit, SignalKey};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Row, Table},
};

pub(crate) fn render_form(
    frame: &mut Frame,
    area: Rect,
    app: &WorkspaceApp,
    form: &BulkForm,
    t: Theme,
) {
    let popup = centered(area, 100, 24);
    frame.render_widget(Clear, popup);
    let block = crate::presentation::panel("Edit selected fields", t, true)
        .border_style(t.accent())
        .padding(ratatui::widgets::Padding::horizontal(1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let chunks = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(7),
        Constraint::Length(2),
        Constraint::Length(3),
    ])
    .split(inner);
    let selected = app.draft.as_ref().map_or(0, |w| w.selected().len());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(format!("{selected} selected signals"), t.heading()),
            Span::styled(
                format!("   {} hidden", app.hidden_selection()),
                if app.hidden_selection() > 0 {
                    t.warning()
                } else {
                    t.dim()
                },
            ),
        ])),
        chunks[0],
    );
    let rows = form
        .fields
        .iter()
        .enumerate()
        .map(|(i, change)| {
            let values = app
                .draft
                .as_ref()
                .map(|w| {
                    w.review()
                        .entries()
                        .iter()
                        .filter(|e| {
                            SignalKey::of_row(&e.row).is_ok_and(|k| w.selected().contains(&k))
                        })
                        .map(|e| e.row.cell(change.field.column()).to_owned())
                        .collect::<std::collections::BTreeSet<_>>()
                })
                .unwrap_or_default();
            let current = if values.len() > 1 {
                "Mixed values".into()
            } else {
                values
                    .first()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .unwrap_or_else(|| "Empty".into())
            };
            let (mode, value) = if form.editing && i == form.cursor {
                (
                    "Set",
                    format!("{}{}", form.input, if t.utf8 { "▏" } else { "|" }),
                )
            } else {
                match &change.edit {
                    FieldEdit::Keep => ("Keep unchanged", current),
                    FieldEdit::Set(v) => ("Set", v.clone()),
                    FieldEdit::Clear => ("Clear", "Remove existing value".into()),
                }
            };
            Row::new(vec![
                Span::styled(
                    change.field.label(),
                    if i == form.cursor {
                        Style::default()
                    } else {
                        t.heading()
                    },
                ),
                Span::styled(
                    mode,
                    if i == form.cursor {
                        Style::default()
                    } else {
                        match change.edit {
                            FieldEdit::Clear => t.warning(),
                            FieldEdit::Set(_) => t.edited(),
                            FieldEdit::Keep => t.dim(),
                        }
                    },
                ),
                Span::raw(t.fit(&value, inner.width.saturating_sub(39) as usize)),
            ])
            .style(if i == form.cursor {
                t.selection()
            } else {
                t.surface()
            })
            // The spacer is part of the row so selection covers it on every backend.
            .height(1 + u16::from(chunks[1].height >= 12))
        })
        .collect::<Vec<_>>();
    frame.render_widget(
        Table::new(
            rows,
            [
                Constraint::Length(14),
                Constraint::Length(18),
                Constraint::Min(10),
            ],
        )
        .header(
            Row::new(["Field", "Action", "Value / current"])
                .style(t.accent().add_modifier(Modifier::BOLD))
                .bottom_margin(1),
        )
        .column_spacing(2),
        chunks[1],
    );
    frame.render_widget(
        Paragraph::new(Line::styled(
            " [ Preview changes ]   F2",
            if form.cursor == form.fields.len() {
                t.selection()
            } else {
                t.accent().add_modifier(Modifier::BOLD)
            },
        )),
        chunks[2],
    );
    let hint = if form.editing {
        "Enter stages this value   Esc cancels this input"
    } else {
        "Tab next   Enter set   c clear   k keep   F2 preview   Esc cancel"
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(t.fit(&form.message, inner.width as usize), t.dim()),
            Line::styled(t.fit(hint, inner.width as usize), t.accent()),
        ]),
        chunks[3],
    );
}
