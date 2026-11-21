//! Read-only latest-observation view over the existing evidence pages.
use crate::theme::Theme;
use crate::workspace_render::panel;
use crossterm::event::KeyCode;
use kyubi_adapter_contract::inspect::{BusinessGroup, BusinessPreview, Page};
use kyubi_core::{RecordRef, SeqId};
use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};
use std::collections::BTreeMap;

struct Entry {
    record: BusinessPreview,
    reference: RecordRef,
}

pub(crate) struct Catalog {
    capacity: usize,
    groups: BTreeMap<BusinessGroup, BTreeMap<String, Entry>>,
    count: usize,
    target: Option<SeqId>,
    group: usize,
    row: usize,
    records_focused: bool,
    pub(crate) visible: bool,
    pub(crate) loading: bool,
    capped: bool,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            capacity: crate::theme::default_ui_policy()
                .business_catalog_capacity
                .get(),
            groups: BTreeMap::new(),
            count: 0,
            target: None,
            group: 0,
            row: 0,
            records_focused: false,
            visible: true,
            loading: true,
            capped: false,
        }
    }
}

impl Catalog {
    pub(crate) fn with_capacity(capacity: std::num::NonZeroUsize) -> Self {
        Self {
            capacity: capacity.get(),
            ..Self::default()
        }
    }
    pub(crate) fn accept(&mut self, page: &Page) -> bool {
        self.target = self.target.or(page.head);
        for evidence in &page.records {
            let Some(record) = &evidence.business else {
                continue;
            };
            if self
                .target
                .is_some_and(|head| evidence.reference.seq > head)
            {
                break;
            }
            if let Some(current) = self
                .groups
                .get(&record.group)
                .and_then(|group| group.get(&record.external_id))
            {
                if current.reference.seq >= evidence.reference.seq {
                    continue;
                }
            } else if self.count == self.capacity {
                self.capped = true;
                self.loading = false;
                return false;
            } else {
                self.count += 1;
            }
            self.groups.entry(record.group.clone()).or_default().insert(
                record.external_id.clone(),
                Entry {
                    record: record.clone(),
                    reference: evidence.reference.clone(),
                },
            );
        }
        self.loading = page.more && page.through.is_some() && page.through < self.target;
        self.loading
    }

    fn records(&self) -> Option<&BTreeMap<String, Entry>> {
        self.groups.values().nth(self.group)
    }

    fn selected(&self) -> Option<&Entry> {
        self.records()?.values().nth(self.row)
    }

    pub(crate) fn reference(&self) -> Option<RecordRef> {
        self.selected().map(|entry| entry.reference.clone())
    }

    pub(crate) fn key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Tab => self.records_focused = !self.records_focused,
            KeyCode::Left => self.records_focused = false,
            KeyCode::Right => self.records_focused = true,
            KeyCode::Up | KeyCode::Char('k') if self.records_focused => {
                self.row = self.row.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if self.records_focused => {
                self.row = (self.row + 1).min(
                    self.records()
                        .map_or(0, |rows| rows.len().saturating_sub(1)),
                );
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.group = self.group.saturating_sub(1);
                self.row = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.group = (self.group + 1).min(self.groups.len().saturating_sub(1));
                self.row = 0;
            }
            _ => {}
        }
    }

    pub(crate) fn render(&self, frame: &mut Frame, t: Theme, error: Option<&str>) {
        let area = frame.area();
        frame.render_widget(Block::default().style(t.surface()), area);
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);
        frame.render_widget(Paragraph::new(" Kyubi / Business ").style(t.bar()), rows[0]);
        let status = if let Some(error) = error {
            (error.to_owned(), t.failure())
        } else if self.loading {
            (
                format!("Loading business records… {} found so far", self.count),
                t.accent(),
            )
        } else if self.capped {
            (
                format!(
                    "Partial results | capacity of {} records reached",
                    self.capacity
                ),
                t.warning(),
            )
        } else {
            (
                format!(
                    "{} latest sealed records | connection health not measured",
                    self.count
                ),
                t.dim(),
            )
        };
        frame.render_widget(
            Paragraph::new(status.0)
                .style(status.1)
                .wrap(Wrap { trim: true }),
            rows[1],
        );
        let wide = area.width >= 110;
        let columns = if wide {
            Layout::horizontal([
                Constraint::Percentage(30),
                Constraint::Percentage(35),
                Constraint::Percentage(35),
            ])
            .split(rows[2])
        } else {
            Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)])
                .split(rows[2])
        };
        let connections = panel(" Observed connections / resources ", t);
        let height = connections.inner(columns[0]).height as usize / 2;
        let start = self.group.saturating_sub(height.saturating_sub(1));
        let mut groups = Vec::new();
        let mut connection = None;
        for (index, (key, entries)) in self.groups.iter().enumerate().skip(start).take(height) {
            let style = if index == self.group && !self.records_focused {
                t.selection()
            } else {
                t.surface()
            };
            if let Some(entry) = entries.values().next() {
                let identity = (&key.scope, &key.instance);
                if connection != Some(identity) {
                    groups.push(Line::styled(
                        format!("{}/{}", key.scope, key.instance),
                        t.heading(),
                    ));
                    connection = Some(identity);
                }
                groups.push(Line::styled(
                    format!("  {} ({})", entry.record.resource, entries.len()),
                    style,
                ));
            }
        }
        if groups.is_empty() && !self.loading && error.is_none() {
            groups.push(Line::styled("No observed connections", t.dim()));
        }
        frame.render_widget(Paragraph::new(groups).block(connections), columns[0]);
        let records = panel(" Latest records ", t);
        let height = records.inner(columns[1]).height as usize;
        let start = self.row.saturating_sub(height.saturating_sub(1));
        let mut lines = Vec::new();
        if let Some(entries) = self.records() {
            for (index, entry) in entries.values().enumerate().skip(start).take(height) {
                let record = &entry.record;
                let status = if record.deleted {
                    "Deleted"
                } else {
                    record.status.as_deref().unwrap_or("Status unavailable")
                };
                let style = if record.deleted {
                    t.warning()
                } else if record.status.is_some() {
                    t.accent()
                } else {
                    t.dim()
                };
                let line = Line::from(vec![
                    Span::raw(format!("{}  ", record.label)),
                    Span::styled(status, style),
                ]);
                lines.push(if index == self.row && self.records_focused {
                    line.style(t.selection())
                } else {
                    line
                });
            }
        }
        frame.render_widget(Paragraph::new(lines).block(records), columns[1]);
        if wide && let Some(entry) = self.selected() {
            let record = &entry.record;
            frame.render_widget(
                Paragraph::new(format!("{}\nExternal ID: {}\nEntity: {}\nEvidence: {}\n\nEnter opens the sealed observation.",
                    record.label, record.external_id, record.group.entity, entry.reference))
                    .wrap(Wrap { trim: true })
                    .block(panel(" Selected record ", t)),
                columns[2],
            );
        }
        frame.render_widget(
            Paragraph::new(
                "Tab focus | j/k select | Enter evidence | w revisions | r refresh | q quit",
            )
            .style(t.bar()),
            rows[3],
        );
    }
}
