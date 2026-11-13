//! Rendering functions: dispatch to per-screen draw functions.

use kyubi_context::mapping_confidence::Confidence;
use kyubi_context::mapping_review::ReviewRow;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Row, Table, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Screen};
use crate::theme::{Theme, status_label};

impl App {
    /// Renders the current screen to `frame`.
    pub fn render(&mut self, frame: &mut Frame) {
        frame.render_widget(
            Block::default().style(Theme::new(self.no_color, self.utf8).surface()),
            frame.area(),
        );
        match &self.screen {
            Screen::List => render_list(frame, self),
            Screen::Detail { .. } => render_detail(frame, self),
            Screen::Filter { .. } => {
                render_list(frame, self);
                render_filter_overlay(frame, self);
            }
            Screen::Confirm { .. } => {
                render_list(frame, self);
                render_confirm_overlay(frame, self);
            }
        }
        if self.help_visible {
            render_help(frame, self);
        }
    }
}

fn theme(app: &App) -> Theme {
    Theme::new(app.no_color, app.utf8)
}

fn panel<'a>(title: impl Into<Line<'a>>, t: Theme) -> Block<'a> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_set(t.borders())
        .border_style(t.accent())
        .title_style(t.accent().add_modifier(Modifier::BOLD))
}

/// The bindings already implemented on each screen, also used by the footer.
fn hints(screen: &Screen) -> &'static [(&'static str, &'static str)] {
    match screen {
        Screen::List => &[
            ("j/k", "move"),
            ("Enter", "detail"),
            ("a", "apply"),
            ("s", "save"),
            ("?", "help"),
            ("/", "search"),
            ("f", "filter"),
            ("y", "Yes"),
            ("n", "No"),
            ("q", "quit"),
        ],
        Screen::Detail { editing: true, .. } => &[
            ("Enter", "accept edit"),
            ("Esc", "cancel edit"),
            ("Backspace", "delete character"),
        ],
        Screen::Detail { .. } => &[
            ("Tab/Shift-Tab", "field"),
            ("e", "edit"),
            ("y", "Yes"),
            ("n", "No"),
            ("Esc/q", "back"),
            ("?", "help"),
        ],
        Screen::Filter { .. } => &[
            ("Tab/Shift-Tab", "field"),
            ("Left/Right/Space", "cycle choice"),
            ("text", "type search"),
            ("Backspace", "delete character"),
            ("Enter", "apply filter"),
            ("Esc", "cancel"),
            ("?", "help"),
        ],
        Screen::Confirm { .. } => &[("y", "apply"), ("n/Esc", "cancel"), ("?", "help")],
    }
}

fn footer(frame: &mut Frame, app: &App, area: Rect) {
    let t = theme(app);
    frame.render_widget(Paragraph::new("").style(t.bar()), area);
    let right = if app.draft_saved {
        "Draft saved"
    } else {
        "Draft not saved"
    };
    let right_width = (right.width() as u16 + 1).min(area.width);
    let left_width = area.width.saturating_sub(right_width + 1);
    let mut spans = vec![Span::raw(" ")];
    for (key, label) in hints(&app.screen) {
        let pair = format!("{key} {label}  ");
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        if used + pair.width() > left_width as usize {
            break;
        }
        spans.push(Span::styled(
            *key,
            Style::default().add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!(" {label}  "), t.dim()));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(t.bar()),
        Rect {
            width: left_width,
            ..area
        },
    );
    frame.render_widget(
        Paragraph::new(right).style(t.bar()),
        Rect {
            x: area.right().saturating_sub(right_width),
            width: right_width,
            ..area
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellKind {
    Status,
    Confidence,
    Source,
    Value,
    Edited,
}
struct Column {
    title: String,
    cap: usize,
    kind: CellKind,
    pick: Box<dyn Fn(&ReviewRow) -> String>,
}
fn columns(app: &App, wide: bool, t: Theme) -> Vec<Column> {
    let mut columns = vec![
        Column {
            title: "Status".into(),
            cap: t
                .status_text(kyubi_context::mapping_rules::MappingStatus::Suggested)
                .width(),
            kind: CellKind::Status,
            pick: Box::new(|_| String::new()),
        },
        Column {
            title: "Conf".into(),
            cap: 6,
            kind: CellKind::Confidence,
            pick: Box::new(|e| e.row.confidence.clone()),
        },
        Column {
            title: "Source".into(),
            cap: 48,
            kind: CellKind::Source,
            pick: Box::new(|e| format!("{}:{}", e.row.device, e.row.address)),
        },
    ];
    let schema = app.session.schema();
    let semantic: Vec<_> = if schema.review_columns().is_empty() {
        schema
            .edit_fields()
            .iter()
            .map(|name| {
                let width = schema
                    .column(name, None)
                    .map_or(name.len(), |column| usize::from(column.width));
                (name.as_str(), schema.label(name), width)
            })
            .collect()
    } else {
        schema
            .review_columns()
            .iter()
            .filter(|column| wide || !column.wide)
            .map(|column| {
                (
                    column.field.as_str(),
                    column.header.as_str(),
                    column.width.get(),
                )
            })
            .collect()
    };
    for (name, header, cap) in semantic {
        let field = name.to_owned();
        columns.push(Column {
            title: header.to_owned(),
            cap,
            kind: CellKind::Value,
            pick: Box::new(move |entry| entry.row.cell(&field).to_owned()),
        });
    }
    columns.push(Column {
        title: "edited".into(),
        cap: 6,
        kind: CellKind::Edited,
        pick: Box::new(|_| String::new()),
    });
    columns
}

fn widths(columns: &[Column], app: &App, room: usize) -> Vec<usize> {
    let mut widths: Vec<_> = columns
        .iter()
        .map(|c| {
            let content = app
                .session
                .entries()
                .iter()
                .map(|e| (c.pick)(e).width())
                .max()
                .unwrap_or(0);
            c.title.width().max(content.min(c.cap))
        })
        .collect();
    widths[0] = columns[0].cap;
    let available = room.saturating_sub(columns.len().saturating_sub(1) * 2);
    while widths.iter().sum::<usize>() > available {
        let widest = widths
            .iter()
            .enumerate()
            .filter(|(i, w)| {
                **w > columns[*i]
                    .title
                    .width()
                    .max(if *i == 0 { columns[0].cap } else { 1 })
            })
            .max_by_key(|(_, w)| **w)
            .map(|(i, _)| i)
            .or_else(|| {
                widths
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| **w > 1)
                    .max_by_key(|(_, w)| **w)
                    .map(|(i, _)| i)
            });
        let Some(i) = widest else { break };
        widths[i] -= 1;
    }
    widths
}

fn render_header(frame: &mut Frame, app: &App, area: Rect, position: &str) {
    let t = theme(app);
    let draft = app
        .ctx
        .draft_path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| "draft.csv".into());
    let title = format!(" Kyubi  Mapping review  {draft}");
    let title_width = area.width.saturating_sub(position.width() as u16 + 2);
    frame.render_widget(Paragraph::new("").style(t.bar()), area);
    frame.render_widget(
        Paragraph::new(t.fit(&title, title_width as usize)).style(t.bar()),
        Rect {
            width: title_width,
            ..area
        },
    );
    frame.render_widget(
        Paragraph::new(position).style(t.bar()),
        Rect {
            x: area.right().saturating_sub(area.width - title_width),
            width: area.width - title_width,
            ..area
        },
    );
}

fn render_list(frame: &mut Frame, app: &mut App) {
    let t = theme(app);
    let area = frame.area();
    let chunks = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(area);
    let view = app.sorted_view();
    let total = view.len();
    app.list_cursor = app.list_cursor.min(total.saturating_sub(1));
    let position = format!(
        "row {} of {total}",
        if total == 0 { 0 } else { app.list_cursor + 1 }
    );
    render_header(frame, app, chunks[0], &position);
    let counts = app.session.counts();
    use kyubi_context::mapping_rules::MappingStatus::{Confirmed, Ignore, Suggested};
    frame.render_widget(
        Paragraph::new(format!(
            " {} {} | {} {} | {} {} | edited {}",
            status_label(Confirmed),
            counts.yes,
            status_label(Ignore),
            counts.no,
            status_label(Suggested),
            counts.not_sure,
            counts.edited
        )),
        chunks[1],
    );
    let panes = Layout::horizontal(if area.width >= 110 {
        vec![Constraint::Min(72), Constraint::Length(34)]
    } else {
        vec![Constraint::Percentage(100)]
    })
    .split(chunks[2]);
    let table_area = panes[0];
    let height = table_area.height.saturating_sub(4) as usize;
    app.list_rows = height.max(1);
    if app.list_cursor < app.scroll_offset {
        app.scroll_offset = app.list_cursor;
    } else if app.list_cursor >= app.scroll_offset + app.list_rows {
        app.scroll_offset = app.list_cursor + 1 - app.list_rows;
    }
    let columns = columns(app, area.width >= 160, t);
    let widths = widths(&columns, app, table_area.width.saturating_sub(2) as usize);
    let header = Row::new(columns.iter().zip(&widths).map(|(c, &width)| {
        Text::from(vec![
            Line::from(t.fit(&c.title, width)),
            Line::from(t.rule().repeat(width)),
        ])
    }))
    .height(2)
    .style(t.accent().add_modifier(Modifier::BOLD));
    let rows: Vec<_> = view
        .iter()
        .skip(app.scroll_offset)
        .take(height)
        .enumerate()
        .map(|(i, se)| {
            let entry = &app.session.entries()[se.session_idx];
            let cells: Vec<_> = columns
                .iter()
                .zip(&widths)
                .map(|(c, &width)| {
                    let (text, style) = match c.kind {
                        CellKind::Status => {
                            (t.status_text(entry.status()), t.status(entry.status()))
                        }
                        CellKind::Edited => (
                            if app.session.is_edited(se.session_idx) {
                                "edited".into()
                            } else {
                                String::new()
                            },
                            t.edited(),
                        ),
                        CellKind::Confidence => {
                            ((c.pick)(entry), t.confidence(&entry.row.confidence))
                        }
                        _ => ((c.pick)(entry), Style::default()),
                    };
                    let empty = text.is_empty();
                    let text = if empty && c.kind != CellKind::Edited {
                        t.empty().to_owned()
                    } else {
                        text
                    };
                    Line::from(Span::styled(
                        t.fit(&text, width),
                        if empty { t.dim() } else { style },
                    ))
                })
                .collect();
            Row::new(cells).style(if i + app.scroll_offset == app.list_cursor {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            })
        })
        .collect();
    frame.render_widget(
        Table::new(rows, widths.iter().map(|&w| Constraint::Length(w as u16)))
            .column_spacing(2)
            .header(header)
            .block(panel(" Mapping ", t)),
        table_area,
    );
    if panes.len() > 1 {
        render_inspector(
            frame,
            app,
            panes[1],
            view.get(app.list_cursor).map(|e| e.session_idx),
        );
    }
    if total == 0 {
        frame.render_widget(
            Paragraph::new("No matching tags. Press f to change filters.").style(t.dim()),
            table_area.inner(ratatui::layout::Margin::new(2, 3)),
        );
    }
    if let Some(message) = &app.status_message {
        frame.render_widget(
            Paragraph::new(t.fit(message, area.width as usize)).style(t.message(message)),
            chunks[3],
        );
    } else {
        let digest: String = app.ctx.open_digest.chars().take(8).collect();
        frame.render_widget(
            Paragraph::new(format!(" Stored mapping: {digest}")).style(t.dim()),
            chunks[3],
        );
    }
    footer(frame, app, chunks[4]);
}

fn render_inspector(frame: &mut Frame, app: &App, area: Rect, index: Option<usize>) {
    let t = theme(app);
    let block = panel(" Selected mapping / Enter detail ", t);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let Some(entry) = index.and_then(|i| app.session.entries().get(i)) else {
        return;
    };
    let r = &entry.row;
    let heading = t.accent().add_modifier(Modifier::BOLD);
    let value = |label: &str, text: &str| {
        Line::from(Span::styled(
            t.fit(
                &format!(
                    "{label}: {}",
                    if text.is_empty() { t.empty() } else { text }
                ),
                inner.width as usize,
            ),
            if text.is_empty() {
                t.dim()
            } else {
                Style::default()
            },
        ))
    };
    let mut lines = vec![
        Line::from(Span::styled("SOURCE", heading)),
        value("Device", &r.device),
        value("Address", &r.address),
        Line::from(""),
        Line::from(Span::styled("MAPPED CONTEXT", heading)),
        Line::from(""),
        Line::from(Span::styled("REVIEW EVIDENCE", heading)),
        value("Confidence", &r.confidence).style(t.confidence(&r.confidence)),
        Line::from(t.fit(&r.confidence_reason, inner.width as usize)),
        Line::from(t.fit(&r.reason, inner.width as usize)),
    ];
    for name in app.session.schema().edit_fields().iter().rev() {
        lines.insert(5, value(app.session.schema().label(name), r.cell(name)));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_detail(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // title
            Constraint::Length(1), // blank
            Constraint::Min(1),    // fields
            Constraint::Length(1), // status bar
            Constraint::Length(1), // help
        ])
        .split(area);

    let (session_idx, focused_field, editing, edit_buf) = match &app.screen {
        Screen::Detail {
            session_idx,
            field,
            editing,
            edit_buf,
        } => (*session_idx, *field, *editing, edit_buf.clone()),
        _ => return,
    };

    let entries = app.session.entries();
    let Some(entry) = entries.get(session_idx) else {
        return;
    };
    let row = &entry.row;

    let title_text = format!("{}  {}", row.device, row.address);
    let count = app.sorted_view().len();
    let position = format!(
        "row {} of {count}",
        if count == 0 { 0 } else { app.list_cursor + 1 }
    );
    render_header(frame, app, chunks[0], &position);
    frame.render_widget(
        Paragraph::new(title_text).style(theme(app).dim()),
        chunks[1],
    );

    let effective = entry.status();
    let conf_text = Confidence::parse(&row.confidence)
        .map(|c| c.as_str())
        .unwrap_or(&row.confidence);

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled(
            format!("  Status:          {}", status_label(effective)),
            theme(app).status(effective),
        )),
        Line::from(Span::styled(
            format!("  Confidence:       {}", conf_text),
            theme(app).confidence(conf_text),
        )),
        Line::from(format!("  Confidence reason:{}", row.confidence_reason)),
        Line::from(format!("  Device:           {}", row.device)),
        Line::from(format!("  Address:          {}", row.address)),
    ];

    for (fi, (label, cell_name)) in app.detail_editable().iter().enumerate() {
        let value = if editing && fi == focused_field {
            format!("[{}{}]", edit_buf, if app.utf8 { "█" } else { "_" })
        } else {
            row.cell(cell_name).to_owned()
        };
        let base = if value.is_empty() {
            theme(app).dim()
        } else {
            Style::default()
        };
        let style = if fi == focused_field {
            base.add_modifier(Modifier::REVERSED)
        } else {
            base
        };
        lines.push(Line::from(Span::styled(
            format!("  {label:<18}{value}"),
            style,
        )));
    }

    lines.push(Line::from(format!("  UoM UCUM:         {}", row.uom_ucum)));
    lines.push(Line::from(format!("  Reason:           {}", row.reason)));
    lines.extend(
        kyubi_context::source_names::review_lines(row)
            .into_iter()
            .map(Line::from),
    );

    let block = panel(
        " Mapping properties / Tab to select, e to edit ",
        theme(app),
    );
    let inner = block.inner(chunks[2]);
    frame.render_widget(block, chunks[2]);
    let visible = inner.height as usize;
    let focus_line = 6 + focused_field;
    let offset = if focus_line >= visible {
        focus_line + 1 - visible
    } else {
        0
    };
    let fields_para = Paragraph::new(lines).scroll((offset as u16, 0));
    frame.render_widget(fields_para, inner);

    let detail_status = if let Some(ref msg) = app.status_message {
        msg.clone()
    } else {
        String::new()
    };
    let status = Paragraph::new(detail_status.clone()).style(theme(app).message(&detail_status));
    frame.render_widget(status, chunks[3]);
    footer(frame, app, chunks[4]);
}

fn render_filter_overlay(frame: &mut Frame, app: &mut App) {
    let Screen::Filter {
        draft_status,
        draft_confidence,
        draft_equipment,
        draft_cells,
        draft_text,
        field,
    } = &app.screen
    else {
        return;
    };
    let mut values = vec![
        (
            "Status".to_owned(),
            draft_status.map(status_label).unwrap_or("Any").to_owned(),
        ),
        (
            "Confidence".to_owned(),
            draft_confidence
                .map(|value| value.as_str())
                .unwrap_or("Any")
                .to_owned(),
        ),
        ("Equipment".to_owned(), draft_equipment.clone()),
    ];
    values.extend(
        draft_cells
            .iter()
            .map(|(name, value)| (app.session.schema().label(name).to_owned(), value.clone())),
    );
    values.push(("Text search".into(), draft_text.clone()));
    let t = theme(app);
    let label_width = values
        .iter()
        .map(|(label, _)| label.width() + 2)
        .max()
        .unwrap_or_default();
    let mut lines: Vec<Line<'static>> = values
        .into_iter()
        .enumerate()
        .map(|(index, (label, value))| {
            let base = match index {
                0 => draft_status.map_or(t.dim(), |status| t.status(status)),
                1 => {
                    draft_confidence.map_or(t.dim(), |confidence| t.confidence(confidence.as_str()))
                }
                _ if value.is_empty() => t.dim(),
                _ => Style::default(),
            };
            let style = if index == *field {
                base.add_modifier(Modifier::REVERSED)
            } else {
                base
            };
            let label = format!("{label}:");
            let value_width = if index < 2 { 14 } else { 16 };
            Line::from(vec![
                Span::raw(format!(" {label:<label_width$}")),
                Span::styled(format!("[{value:<value_width$}]"), style),
            ])
        })
        .collect();
    lines.push(Line::raw(""));
    lines.push(Line::raw(" Tab next  Enter apply  Esc cancel"));
    lines.push(Line::raw(""));
    let height = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let dialog = centered_rect(52, height, frame.area());
    frame.render_widget(Clear, dialog);
    let block = panel(" Filter ", t);
    let inner = block.inner(dialog);
    frame.render_widget(block, dialog);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn centered_rect(width: u16, height: u16, r: Rect) -> Rect {
    let x = r.x + r.width.saturating_sub(width) / 2;
    let y = r.y + r.height.saturating_sub(height) / 2;
    Rect {
        x,
        y,
        width: width.min(r.width),
        height: height.min(r.height),
    }
}

fn render_confirm_overlay(frame: &mut Frame, app: &App) {
    let text = match &app.screen {
        Screen::Confirm { text } => text.clone(),
        _ => return,
    };
    let area = frame.area();
    let dialog = centered_rect(66, 18, area);
    frame.render_widget(Clear, dialog);
    frame.render_widget(
        Paragraph::new(text.as_str())
            .block(panel(" Confirm apply ", theme(app)))
            .wrap(Wrap { trim: false }),
        dialog,
    );
}

fn render_help(frame: &mut Frame, app: &App) {
    let t = theme(app);
    let name = match app.screen {
        Screen::List => "Mapping review",
        Screen::Detail { .. } => "Detail",
        Screen::Filter { .. } => "Filter",
        Screen::Confirm { .. } => "Confirm apply",
    };
    let mut keys = hints(&app.screen).to_vec();
    if matches!(app.screen, Screen::List) {
        keys.extend([("Up/Down", "move"), ("Ctrl-C", "quit")]);
    }
    let dialog = centered_rect(62, (keys.len() as u16 + 5).min(23), frame.area());
    frame.render_widget(Clear, dialog);
    let block = panel(format!(" Help / {name} "), t);
    let inner = block.inner(dialog);
    frame.render_widget(block, dialog);
    let mut lines: Vec<_> = keys
        .iter()
        .map(|(key, label)| {
            Line::from(vec![
                Span::styled(
                    format!(" {key:<21}"),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(*label, t.dim()),
            ])
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(" Esc or ? closes help", t.dim())));
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Plain terminal text for reproducible example dumps (wide cells counted once).
pub fn plain_text(buffer: &ratatui::buffer::Buffer) -> String {
    let mut out = String::new();
    for y in buffer.area.y..buffer.area.bottom() {
        let mut x = buffer.area.x;
        while x < buffer.area.right() {
            if let Some(cell) = buffer.cell((x, y)) {
                out.push_str(cell.symbol());
                x += cell.symbol().width().max(1) as u16;
            } else {
                x += 1;
            }
        }
        out.push('\n');
    }
    out
}
