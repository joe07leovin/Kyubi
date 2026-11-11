//! Responsive workspace panels, using the existing terminal theme.
use crate::theme::Theme;
use crate::workspace::ReferenceBrowser;
use crate::workspace::{BULK_ACTIONS, Screen, WorkspaceApp};
use kyubi_context::mapping_workspace::SignalKey;
use kyubi_core::ports::WorkspaceReferenceKind;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Paragraph, Row, Table, Wrap},
};

pub(crate) fn panel(title: &str, t: Theme) -> Block<'_> {
    crate::presentation::panel(title, t, false)
}
pub(crate) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}
fn overlay(frame: &mut Frame, area: Rect, title: &str, text: Text<'_>, t: Theme) {
    let area = crate::presentation::card(area, title, &text, "");
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(text)
            .block(
                crate::presentation::panel(title, t, true)
                    .border_style(t.accent())
                    .padding(ratatui::widgets::Padding::horizontal(1)),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

pub(crate) fn render_reference(
    frame: &mut Frame,
    area: Rect,
    t: Theme,
    browser: &ReferenceBrowser,
    linked: bool,
) {
    let ReferenceBrowser {
        kind,
        data,
        cursor,
        scroll,
    } = browser;
    let (kind, data, cursor, scroll) = (*kind, data.as_ref(), *cursor, *scroll);
    let model = kind == WorkspaceReferenceKind::Model;
    let title = if model { " Plant model " } else { " Ontology " };
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .split(area);
    frame.render_widget(Block::default().style(t.surface()), area);
    frame.render_widget(
        Paragraph::new(" Kyubi  /  Read-only reference").style(t.bar()),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new(if model {
            "Up/Down select | Enter class | PgUp/PgDn details | r refresh | Esc back"
        } else if linked {
            "Up/Down select | PgUp/PgDn details | r refresh | Esc back to equipment"
        } else {
            "Up/Down select | PgUp/PgDn details | r refresh | Esc back"
        })
        .style(t.bar()),
        rows[2],
    );
    let view = match data {
        Ok(view) if !view.entries.is_empty() => view,
        Ok(view) => {
            frame.render_widget(
                Paragraph::new(format!("{}\nNo entries to display.", view.summary))
                    .wrap(Wrap { trim: true })
                    .block(panel(title, t)),
                rows[1],
            );
            return;
        }
        Err(error) => {
            frame.render_widget(
                Paragraph::new(error.as_str())
                    .style(t.failure())
                    .wrap(Wrap { trim: true })
                    .block(panel(title, t)),
                rows[1],
            );
            return;
        }
    };
    let panes = if area.width >= 100 {
        Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)]).split(rows[1])
    } else {
        Layout::vertical([Constraint::Percentage(44), Constraint::Percentage(56)]).split(rows[1])
    };
    let block = crate::presentation::panel(title, t, true);
    let inside = block.inner(panes[0]);
    let capacity = usize::from(inside.height.saturating_sub(1));
    let start = cursor.saturating_sub(capacity.saturating_sub(1));
    let mut lines = vec![Line::styled(
        t.fit(&view.summary, inside.width as usize),
        t.dim(),
    )];
    lines.extend(
        view.entries
            .iter()
            .enumerate()
            .skip(start)
            .take(capacity)
            .map(|(index, entry)| {
                Line::styled(
                    t.row(&entry.label, inside.width as usize),
                    if index == cursor {
                        t.selection()
                    } else {
                        t.surface()
                    },
                )
            }),
    );
    frame.render_widget(Paragraph::new(lines).block(block), panes[0]);
    if let Some(entry) = view.entries.get(cursor) {
        let details = std::iter::once(Line::styled(entry.label.as_str(), t.heading()))
            .chain(
                entry
                    .details
                    .iter()
                    .map(|line| crate::presentation::detail(line, t)),
            )
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(details)
                .wrap(Wrap { trim: true })
                .scroll((scroll, 0))
                .block(panel(" Selected entry ", t)),
            panes[1],
        );
    }
}

impl WorkspaceApp {
    /// Render metadata, explicit selection, collection intent and meaning.
    pub fn render(&mut self, frame: &mut Frame) {
        let mut t = self.appearance_theme;
        t.no_color = self.no_color || !self.utf8;
        t.utf8 = self.utf8;
        let t = t.with_nerd_icons(self.nerd_icons);
        let area = frame.area();
        frame.render_widget(Block::default().style(t.surface()), area);
        if let Screen::Settings(form) = &self.screen {
            form.render(frame, area, t);
            return;
        }
        if let Screen::Setup(form) = &mut self.screen {
            form.render(frame, area, t);
            return;
        }
        if let Screen::Reference(browser) = &self.screen {
            render_reference(frame, area, t, browser, false);
            return;
        }
        if let Screen::BusinessPreview(status) = &self.screen {
            use crate::workspace::BusinessPreviewState::*;
            let mut lines = vec![Line::styled("Business connection preview", t.heading())];
            let (message, hint) = match status {
                Previewing => ("Reading one page…", "Esc Back"),
                Previewed(Ok(message)) => {
                    (message.as_str(), "d Review delivery | r Retry | Esc Back")
                }
                Previewed(Err(message)) | Delivered(Ok(message) | Err(message)) => {
                    (message.as_str(), "r Preview again | Esc Back")
                }
                Review(message) => (
                    message.as_str(),
                    "y Deliver one snapshot traversal | Esc Back",
                ),
                Delivering => (
                    "Reading and delivering through the durable outbox…",
                    "Waiting for the adapter",
                ),
            };
            lines.extend(message.lines().map(Line::from));
            lines.push(Line::styled(hint, t.accent()));
            if matches!(status, Review(_)) {
                overlay(
                    frame,
                    area,
                    "Review business delivery",
                    Text::from(lines),
                    t,
                );
                return;
            }

            frame.render_widget(
                Paragraph::new(lines)
                    .block(Block::default().borders(Borders::ALL))
                    .wrap(ratatui::widgets::Wrap { trim: false })
                    .style(t.surface()),
                area,
            );
            return;
        }
        if let Screen::ConnectionPreview(form) = &self.screen {
            if let Some(review) = &form.review {
                overlay(
                    frame,
                    area,
                    "Review first connection",
                    Text::from(vec![
                        Line::from(review.summary.as_str()),
                        Line::from(
                            "Collection remains disabled until signals are selected and applied.",
                        ),
                        Line::styled("[y] Configure   [Esc] Keep editing", t.success()),
                    ]),
                    t,
                );
                return;
            }
            let mut lines = vec![
                Line::styled("Add connection · Source preview", t.heading()),
                Line::from("Review the installed adapter requirements before testing"),
            ];
            lines.extend(
                form.fields()
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, value))| {
                        let text = format!("{label}  {value}");
                        if index == form.field {
                            Line::styled(text, t.selection())
                        } else {
                            Line::from(text)
                        }
                    }),
            );
            if form.pending {
                lines.push(Line::from("Connecting and browsing…"));
            } else if let Some(result) = &form.result {
                let message = match result {
                    Ok(message) | Err(message) => message,
                };
                lines.extend(message.lines().map(Line::from));
            }
            lines.push(Line::styled(
                "Tab Field | Enter Test | Ctrl+S Save proposal | Ctrl+R Review | Esc Back",
                t.accent(),
            ));
            lines.push(Line::from(
                "Proposals stay inactive. Active configuration and collection are unchanged.",
            ));
            frame.render_widget(
                Paragraph::new(lines)
                    .block(Block::default().borders(Borders::ALL))
                    .wrap(ratatui::widgets::Wrap { trim: false })
                    .style(t.surface()),
                area,
            );
            return;
        }
        if let Screen::Storage { paths, check } = &self.screen {
            let mut lines = vec![
                Line::styled("Workspace storage", t.heading()),
                Line::from("Configured paths"),
            ];
            if let Some(paths) = paths {
                lines.extend([
                    Line::from(format!("Configuration  {}", paths.config.display())),
                    Line::from(format!("Runtime state  {}", paths.state.display())),
                    Line::from(format!("Raw WAL        {}", paths.wal.display())),
                ]);
            } else {
                lines.push(Line::from("Storage paths unavailable"));
            }
            lines.push(match check {
                None => Line::from("Checking WAL filesystem…"),
                Some(Ok(filesystem)) => {
                    Line::from(format!("WAL filesystem: {filesystem} (supported)"))
                }
                Some(Err(error)) => Line::from(error.as_str()),
            });
            lines.push(Line::from(
                "Volume identity, capacity and encryption are unverified.",
            ));
            lines.push(Line::styled("r Recheck | Esc Back", t.accent()));
            frame.render_widget(
                Paragraph::new(lines)
                    .block(Block::default().borders(Borders::ALL))
                    .wrap(ratatui::widgets::Wrap { trim: false })
                    .style(t.surface()),
                area,
            );
            return;
        }
        frame.render_widget(Block::default().style(t.surface()), area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(3),
                Constraint::Length(2),
                Constraint::Length(1),
            ])
            .split(area);
        let workspace_name = self
            .connections
            .get(self.connection)
            .map(|c| c.id.as_str())
            .unwrap_or("No connection");
        frame.render_widget(
            Paragraph::new(t.fit(
                &format!(" Kyubi  /  {workspace_name}  /  Engineering workspace     Metadata only"),
                area.width as usize,
            ))
            .style(t.bar().add_modifier(Modifier::BOLD)),
            chunks[0],
        );
        let action = "[ Add connection  Shift+A ]";
        let action_row = Rect::new(
            area.x,
            chunks[0].y.saturating_add(1),
            area.width,
            u16::from(chunks[0].height > 1),
        );
        self.add_connection_hit = (action_row.height > 0).then_some(Rect::new(
            action_row.x,
            action_row.y,
            (action.len() as u16).min(action_row.width),
            action_row.height,
        ));
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    action,
                    if self.add_connection_focus {
                        t.selection()
                    } else {
                        t.accent()
                    },
                ),
                Span::styled("  Shift+Tab focus action · Enter opens", t.dim()),
            ])),
            action_row,
        );
        // Connected navigation plus stacked work/inspector panes, matching the
        // reference. The main split keeps roughly three fifths for signals.
        let nav_width = (area.width / 4).clamp(24, 36);
        let columns = Layout::horizontal([Constraint::Length(nav_width), Constraint::Min(20)])
            .split(chunks[1]);
        let nodes = self.tree();
        self.tree_cursor = self.tree_cursor.min(nodes.len().saturating_sub(1));
        let capacity = columns[0].height.saturating_sub(4).max(1) as usize;
        let mut last_children = std::collections::BTreeMap::new();
        for node in &nodes {
            if node.path.len() > 1 {
                last_children.insert(node.path[..node.path.len() - 1].to_vec(), node.path.clone());
            }
        }
        let mut tree_lines = Vec::new();
        let mut cursor_line = 0;
        for (i, node) in nodes.iter().enumerate() {
            if i == self.tree_cursor {
                cursor_line = tree_lines.len();
            }
            let depth = node.path.len().saturating_sub(1);
            let symbol = if node.branch {
                t.chevron(node.count > 0 && !self.collapsed.contains(&node.path))
            } else {
                t.leaf()
            };
            let label = node
                .path
                .last()
                .map(String::as_str)
                .filter(|v| !v.is_empty())
                .unwrap_or("Unassigned");
            let active = self.scope.as_ref() == Some(&node.path);
            let count = if node.count == 0 {
                String::new()
            } else if nav_width >= 26 || depth == 0 {
                format!(" ({})", node.count)
            } else {
                String::new()
            };
            let mut guides = String::new();
            for level in 1..depth {
                let ancestor = &node.path[..level + 1];
                let last = last_children
                    .get(&node.path[..level])
                    .is_some_and(|p| p == ancestor);
                guides.push_str(if last {
                    "  "
                } else if t.utf8 {
                    "│ "
                } else {
                    "| "
                });
            }
            if depth > 0 {
                let last = last_children
                    .get(&node.path[..depth])
                    .is_some_and(|p| p == &node.path);
                guides.push_str(match (t.utf8, last) {
                    (true, true) => "└─",
                    (true, false) => "├─",
                    (false, true) => "`-",
                    (false, false) => "+-",
                });
            }
            tree_lines.push(Line::styled(
                t.fit(
                    &format!(
                        "{guides}{symbol} {}{label}{}{count}",
                        t.tree_icon(depth),
                        if active { " *" } else { "" }
                    ),
                    columns[0].width.saturating_sub(4) as usize,
                ),
                if i == self.tree_cursor && self.connection_focus {
                    t.selection()
                } else if active {
                    t.heading()
                } else if depth == 0 {
                    t.accent().add_modifier(Modifier::BOLD)
                } else {
                    t.surface()
                },
            ));
            if depth == 0 && node.count == 0 {
                let status = if self.browsed.contains(label) {
                    "  No signals found"
                } else {
                    "  Not browsed"
                };
                tree_lines.push(Line::styled(
                    t.fit(status, columns[0].width.saturating_sub(4) as usize),
                    t.warning(),
                ));
            }
        }
        if cursor_line < self.tree_offset {
            self.tree_offset = cursor_line;
        }
        if cursor_line >= self.tree_offset + capacity {
            self.tree_offset = cursor_line + 1 - capacity;
        }
        let tree_lines = tree_lines
            .into_iter()
            .skip(self.tree_offset)
            .take(capacity)
            .collect::<Vec<_>>();
        let mut tree_block = panel(
            if self.busy {
                "Plant / browsing"
            } else {
                "Plant structure"
            },
            t,
        )
        .padding(ratatui::widgets::Padding::new(1, 1, 1, 0));
        if self.connection_focus && t.focus_enabled {
            tree_block = tree_block
                .borders(Borders::ALL)
                .border_style(t.accent())
                .title_style(t.heading());
        }
        frame.render_widget(Paragraph::new(tree_lines).block(tree_block), columns[0]);
        let right = Layout::vertical([
            Constraint::Min(7),
            Constraint::Length((u32::from(chunks[1].height) * 382 / 1000) as u16),
        ])
        .split(columns[1]);
        let (table_area, inspector) = (right[0], right[1]);
        let view = self.view();
        self.page_rows = table_area.height.saturating_sub(4).max(1) as usize;
        if self.cursor < self.offset {
            self.offset = self.cursor;
        } else if self.cursor >= self.offset + self.page_rows {
            self.offset = self.cursor + 1 - self.page_rows;
        }
        let selected = self.draft.as_ref().map_or(0, |w| w.selected().len());
        let title = format!(
            "Signals {} / {} | selected {} ({} hidden)",
            if view.is_empty() { 0 } else { self.cursor + 1 },
            view.len(),
            selected,
            self.hidden_selection()
        );
        let detailed = table_area.width >= 95;
        let equipment_column = table_area.width >= 70;
        let schema = self.draft.as_ref().map(|draft| draft.review().schema());
        let member = schema.and_then(|schema| schema.member_field());
        let owner = schema.and_then(|schema| schema.owner_field());
        let mut headers = vec![
            "Sel",
            "Collect",
            "Answer",
            member
                .and_then(|name| schema.map(|schema| schema.label(name)))
                .unwrap_or("Source"),
        ];
        let mut caps = vec![3u16, 7, 10, 24];
        if detailed {
            headers.extend(["UoM", "Conf"]);
            caps.extend([6, 6]);
        }
        if equipment_column {
            headers.push(
                owner
                    .and_then(|name| schema.map(|schema| schema.label(name)))
                    .unwrap_or("Context"),
            );
            caps.push(16);
        }
        let budget = table_area
            .width
            .saturating_sub(4 + 2 * caps.len().saturating_sub(1) as u16)
            as usize;
        while caps.iter().map(|w| *w as usize).sum::<usize>() > budget {
            let index = caps
                .iter()
                .enumerate()
                .max_by_key(|(_, w)| *w)
                .map(|(i, _)| i)
                .unwrap_or(0);
            if caps[index] == 0 {
                break;
            }
            caps[index] -= 1;
        }
        let widths = caps
            .iter()
            .map(|w| Constraint::Length(*w))
            .collect::<Vec<_>>();
        let rows = view
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.page_rows)
            .filter_map(|(position, index)| {
                let w = self.draft.as_ref()?;
                let entry = &w.review().entries()[*index];
                let key = SignalKey::of_row(&entry.row).ok()?;
                let mut cells = vec![
                    Span::styled(
                        if w.selected().contains(&key) {
                            "[x]"
                        } else {
                            "[ ]"
                        },
                        t.edited(),
                    ),
                    Span::styled(
                        if w.is_collected(&key) { "On" } else { "Off" },
                        if w.is_collected(&key) {
                            t.accent()
                        } else {
                            t.dim()
                        },
                    ),
                    Span::styled(t.status_text(entry.status()), t.status(entry.status())),
                    Span::styled(
                        member.map_or_else(
                            || entry.row.source_name().to_owned(),
                            |name| entry.row.cell(name).to_owned(),
                        ),
                        t.heading(),
                    ),
                ];
                if detailed {
                    cells.push(Span::raw(if entry.row.uom.is_empty() {
                        t.empty().into()
                    } else {
                        entry.row.uom.clone()
                    }));
                    cells.push(Span::styled(
                        entry.row.confidence.clone(),
                        t.confidence(&entry.row.confidence),
                    ));
                }
                if equipment_column {
                    cells.push(Span::raw(
                        owner.map_or("", |name| entry.row.cell(name)).to_owned(),
                    ));
                }
                let cells = cells
                    .into_iter()
                    .zip(&caps)
                    .map(|(mut cell, width)| {
                        cell.content = t.fit(&cell.content, *width as usize).into();
                        if position == self.cursor && !self.connection_focus {
                            cell.style = Style::default();
                        }
                        cell
                    })
                    .collect::<Vec<_>>();
                Some(
                    Row::new(cells).style(if position == self.cursor && !self.connection_focus {
                        t.selection()
                    } else {
                        Style::default()
                    }),
                )
            })
            .collect::<Vec<_>>();
        let scope = self
            .scope
            .as_ref()
            .map(|p| {
                p.iter()
                    .skip(1)
                    .map(|x| if x.is_empty() { "Unassigned" } else { x })
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
            .unwrap_or_else(|| "All discovered signals".into());
        frame.render_widget(
            Table::new(rows, widths)
                .header(
                    Row::new(headers)
                        .style(
                            t.accent()
                                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                        )
                        .bottom_margin(1),
                )
                .column_spacing(2)
                .block(
                    panel(&title, t)
                        .borders(if self.connection_focus || !t.focus_enabled {
                            Borders::TOP
                        } else {
                            Borders::ALL
                        })
                        .border_style(if self.connection_focus {
                            t.dim()
                        } else {
                            t.accent()
                        })
                        .padding(ratatui::widgets::Padding::horizontal(1)),
                ),
            table_area,
        );
        if self.busy || (self.draft.is_none() && !self.connections.is_empty()) {
            let (title, message) = if self.busy {
                (" Loading signals ", self.message.as_str())
            } else {
                (
                    " Browse a connection ",
                    "Select a connection and press Enter to discover its signals.\nE Edit connection settings\nP Adapter operating settings\nm Model   o Ontology",
                )
            };
            frame.render_widget(Clear, table_area);
            frame.render_widget(
                Paragraph::new(message)
                    .wrap(Wrap { trim: true })
                    .block(panel(title, t)),
                table_area,
            );
        }
        crate::workspace_inspector::render(frame, inspector, self, t, false, 0);
        let counts = self
            .draft
            .as_ref()
            .map(|w| {
                let c = w.review().counts();
                format!(
                    "Yes {} | No {} | Not sure {} | {}",
                    c.yes,
                    c.no,
                    c.not_sure,
                    if self.dirty {
                        "Draft not saved"
                    } else {
                        "Draft saved / unchanged"
                    }
                )
            })
            .unwrap_or_default();
        frame.render_widget(
            Paragraph::new(format!(
                "{counts}\n{}",
                t.fit(&format!("{scope}: {}", self.message), area.width as usize)
            ))
            .style(t.dim())
            .wrap(Wrap { trim: false }),
            chunks[2],
        );
        let modal_hints = match &self.screen {
            Screen::Bulk { .. } => Some("Up/Down choose   Enter continue   Esc cancel"),
            Screen::BulkFields(form) if form.editing => {
                Some("Enter stage this value   Esc cancel input")
            }
            Screen::BulkFields(_) => {
                Some("Tab field   Enter set   c clear   k keep   F2 preview   Esc cancel")
            }
            Screen::BulkFieldsConfirm { .. } => {
                Some("j/k scroll   y update draft   Esc back to staged fields")
            }
            Screen::Inspector { .. } => Some("Left/Right tabs   j/k scroll   PgDn page   Esc back"),
            _ => None,
        };
        let hints = if let Some(hints) = modal_hints {
            hints
        } else if area.width < 110 && !self.connection_focus {
            "Ctrl+E source | Space select | * visible | c clear | b bulk | Tab tree | ?"
        } else if self.connection_focus {
            "Ctrl+G settings | E edit | Tab focus | Enter browse | r refresh | ? help | q quit"
        } else {
            "Ctrl+E source settings | Space select | * visible | c clear | b bulk | t pattern | i details | / search | a apply | s save | ?"
        };
        frame.render_widget(
            Paragraph::new(t.fit(hints, area.width as usize))
                .style(t.dim())
                .alignment(ratatui::layout::Alignment::Right),
            chunks[3],
        );
        if !matches!(self.screen, Screen::Review) {
            let backdrop = Rect::new(
                area.x,
                area.y.saturating_add(1),
                area.width,
                area.height.saturating_sub(2),
            );
            frame.render_widget(Clear, backdrop);
            frame.render_widget(Block::default().style(t.surface()), backdrop);
        }
        match &self.screen {
            Screen::Review
            | Screen::Settings(_)
            | Screen::Reference(_)
            | Screen::Storage { .. }
            | Screen::BusinessPreview(_)
            | Screen::ConnectionPreview(_)
            | Screen::Setup(_) => {}
            Screen::Inspector { scroll } => {
                let popup = centered(area, 100, area.height.saturating_sub(2));
                frame.render_widget(Clear, popup);
                crate::workspace_inspector::render(frame, popup, self, t, true, *scroll);
            }
            Screen::Search(value) => overlay(
                frame,
                centered(area, 70, 7),
                "Search metadata",
                Text::raw(format!(
                    "{value}_\n\nEnter: filter | Esc: cancel | Backspace: delete\nMatches source and all retained signal fields."
                )),
                t,
            ),
            Screen::Bulk { action } => {
                let mut lines = vec![
                    Line::styled(
                        format!(
                            "{selected} selected signals ({} hidden)",
                            self.hidden_selection()
                        ),
                        t.heading(),
                    ),
                    Line::raw(""),
                ];
                lines.extend(BULK_ACTIONS.iter().enumerate().map(|(i, label)| {
                    Line::styled(
                        format!(
                            " {} {label}",
                            if i == *action { t.chevron(false) } else { " " }
                        ),
                        if i == *action {
                            t.selection()
                        } else {
                            t.surface()
                        },
                    )
                }));
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    "Up/Down choose   Enter continue   Esc cancel",
                    t.dim(),
                ));
                overlay(
                    frame,
                    centered(area, 68, 15),
                    "Selected signals",
                    Text::from(lines),
                    t,
                );
            }
            Screen::BulkConfirm { action } => overlay(
                frame,
                centered(area, 74, 10),
                "Confirm selected signals",
                Text::raw(format!(
                    "{}\n\nExactly {selected} selected signals ({} hidden).\nNo other signals change.\n\ny: confirm   Esc: cancel",
                    BULK_ACTIONS[(*action).min(4)],
                    self.hidden_selection()
                )),
                t,
            ),
            Screen::BulkFields(form) => crate::bulk_render::render_form(frame, area, self, form, t),
            Screen::BulkFieldsConfirm { plan, scroll, .. } => {
                let content = Text::from(crate::bulk_form::preview_text(
                    plan,
                    self.hidden_selection(),
                ));
                let popup = crate::presentation::card(
                    area,
                    "Preview field edits",
                    &content,
                    "[y] Confirm   [Esc] Keep editing",
                );
                frame.render_widget(Clear, popup);
                frame.render_widget(
                    Paragraph::new(crate::bulk_form::preview_text(
                        plan,
                        self.hidden_selection(),
                    ))
                    .block(
                        crate::presentation::panel("Preview field edits", t, true)
                            .title_bottom(Line::styled(
                                "[y] Confirm   [Esc] Keep editing",
                                t.success(),
                            ))
                            .border_style(t.accent())
                            .padding(ratatui::widgets::Padding::horizontal(1)),
                    )
                    .wrap(Wrap { trim: false })
                    .scroll((*scroll, 0)),
                    popup,
                );
            }
            Screen::Edit {
                key,
                field,
                value,
                editing,
            } => {
                let mut lines = vec![Line::raw(
                    t.fit(&format!("{}:{}", key.device, key.address), 65),
                )];
                for (i, f) in self.row_fields().iter().enumerate() {
                    let cell = self
                        .draft
                        .as_ref()
                        .and_then(|w| {
                            w.review()
                                .entries()
                                .iter()
                                .find(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(key))
                        })
                        .map(|e| e.row.cell(f.column()))
                        .unwrap_or("");
                    lines.push(Line::styled(
                        format!(
                            "{} {}: {}",
                            if i == *field { ">" } else { " " },
                            f.label(),
                            if *editing && i == *field { value } else { cell }
                        ),
                        if i == *field {
                            Style::default().add_modifier(Modifier::REVERSED)
                        } else {
                            Style::default()
                        },
                    ));
                }
                lines.push(Line::raw("Up/Down/Tab field | Enter/e edit | Esc back"));
                overlay(
                    frame,
                    centered(area, 76, self.row_fields().len() as u16 + 6),
                    "Signal meaning (source identity is read-only)",
                    Text::from(lines),
                    t,
                );
            }
            Screen::Apply { text, scroll } => {
                let content = Text::from(text.as_str());
                let actions = "[y] Apply   [Esc] Keep editing";
                let target = crate::presentation::card(area, "Apply workspace", &content, actions);
                frame.render_widget(Clear, target);
                frame.render_widget(
                    Paragraph::new(text.as_str())
                        .block(
                            crate::presentation::panel("Apply workspace", t, true)
                                .title_bottom(Line::styled(actions, t.success())),
                        )
                        .wrap(Wrap { trim: false })
                        .scroll((*scroll, 0)),
                    target,
                );
            }
            Screen::Templates { names, cursor, .. } => {
                let mut lines = vec![Line::styled(
                    "Capture reviewed equipment as new pattern",
                    if *cursor == 0 {
                        Style::default().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::default()
                    },
                )];
                for (i, name) in names.iter().enumerate() {
                    lines.push(Line::styled(
                        format!("Propose pattern: {name}"),
                        if i + 1 == *cursor {
                            Style::default().add_modifier(Modifier::REVERSED)
                        } else {
                            Style::default()
                        },
                    ));
                }
                lines.push(Line::raw("Up/Down choose | Enter continue | Esc cancel"));
                overlay(
                    frame,
                    centered(area, 84, 18),
                    "Reviewed equipment patterns",
                    Text::from(lines),
                    t,
                );
            }
            Screen::CaptureTemplate { name, .. } => overlay(
                frame,
                centered(area, 82, 9),
                "Store reviewed pattern",
                Text::raw(format!(
                    "Name: {name}_\nOnly Yes fields of the focused equipment are captured.\nNo source addresses or place are copied.\nEnter stores pattern | Esc cancels"
                )),
                t,
            ),
            Screen::TemplatePreview { text, scroll, .. } => {
                let content = Text::from(text.as_str());
                let actions = "[y] Accept proposals   [Esc] Keep editing";
                let target =
                    crate::presentation::card(area, "Semantic proposals", &content, actions);
                frame.render_widget(Clear, target);
                frame.render_widget(
                    Paragraph::new(text.as_str())
                        .block(panel(
                            "Semantic proposals: j/k scroll | y accept | Esc cancel",
                            t,
                        ))
                        .wrap(Wrap { trim: false })
                        .scroll((*scroll, 0)),
                    target,
                );
            }
            Screen::Problem { text, scroll } => {
                let content = Text::from(text.as_str());
                let actions = "[Esc] Keep editing";
                let target = crate::presentation::card(area, "Changes refused", &content, actions);
                frame.render_widget(Clear, target);
                frame.render_widget(
                    Paragraph::new(text.as_str())
                        .block(panel("Refused: j/k scroll | Esc back | edits retained", t))
                        .style(t.failure())
                        .wrap(Wrap { trim: false })
                        .scroll((*scroll, 0)),
                    target,
                );
            }
            Screen::Quit => overlay(
                frame,
                centered(area, 66, 7),
                "Unsaved workspace",
                Text::raw(
                    "s: save and quit\nd: discard unsaved edits and quit\nEsc: continue editing\nExisting saved draft remains when unsaved edits are discarded.",
                ),
                t,
            ),
        }
        if self.help {
            overlay(
                frame,
                centered(area, 92, 22),
                "Workspace keys",
                Text::raw(
                    "Tab: connections / signals\nCtrl+G: runtime settings; P: adapter operating settings\nm: plant model; o: ontology; S: storage paths; A: add connection\nB: preview business connection\nTree: Up/Down choose; Enter opens a branch or browses an empty connection\nLeft/Right fold/unfold; r refreshes the focused connection\nEsc during browse: cancel; previous draft unchanged\nSignals: j/k or arrows move; Enter/e edit meaning; Ctrl+E source settings\n[ / ]: inspector Meaning / Source / Review pages\ni: expanded inspector; Left/Right tabs; j/k scroll; Esc back\n/: search; f: cycle All / Not sure / Yes / No\nSpace: toggle row; *: select visible or clear visible when all are selected\ng: select full equipment (connection + place + name)\nc: clear selection; hidden selections remain explicit\nb: selected actions, including multi-field form\nForm: Tab/Shift+Tab field, Enter set, c clear, k keep, F2 preview\nPreview: y updates draft, Esc returns to the staged form\ny/n/u: THIS ROW mapping Yes / No / Not sure\ns: save retained draft; a: preview WHOLE workspace\nApply preview: j/k/PgDn scroll; y applies; Esc cancels\nr: refresh metadata preserving edits and original bases\nt: reviewed pattern capture / target proposals\nq or Ctrl+C: guarded quit; ? or Esc: close help\n\nBrowsing is not live collection. Collection and mapping\nanswers are independent. Apply requires run restart.\nNo export needed. No PLC writes.\nConnection creation/credentials remain in configuration.",
                ),
                t,
            );
        }
    }
}
