//! Bounded evidence controller. It never decodes bytes or opens a storage adapter.
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use kyubi_adapter_contract::inspect::*;
use kyubi_core::{LogKind, RecordRef, SeqId};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::Line,
    widgets::{Block, Clear, Paragraph, Wrap},
};

const BUSINESS: &str = "kind:businessobservation";

/// A background read; at most one runs and one newer intent is retained.
#[derive(Debug, Clone)]
pub enum Job {
    /// One bounded page.
    Page(PageRequest),
    /// Head-only polling preserves the visible page and selection.
    Head(LogKind),
}
/// Background read result.
#[derive(Debug, Clone)]
pub enum Reply {
    /// A page.
    Page(Page),
    /// A sampled head.
    Head(Option<SeqId>),
}
#[derive(Clone)]
struct Bookmark {
    request: PageRequest,
    selected: Option<SeqId>,
}
/// Immutable timeline browser with bounded navigation and follow buffers.
pub struct InspectApp {
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    business: bool,
    catalog: Option<crate::business_catalog::Catalog>,
    request: PageRequest,
    page: Option<Page>,
    selected: usize,
    wanted: Option<SeqId>,
    history: Vec<Bookmark>,
    revision: u64,
    pending: Option<Job>,
    busy: bool,
    reading_page: bool,
    follow: bool,
    observed: Option<SeqId>,
    error: Option<String>,
    help: bool,
    details: bool,
    scroll: u16,
    link: usize,
    editing: Option<String>,
    pub(crate) theme: Theme,
}
impl InspectApp {
    /// Capture the same validated limits as the evidence backend at terminal entry.
    pub fn with_policy(
        mut self,
        policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    ) -> Self {
        self.policy = policy;
        self
    }

    /// Start lazily: the shell dispatches the first read only after opening Inspect.
    pub fn new(theme: Theme) -> Self {
        Self::with_view(theme, false)
    }
    /// Start the Business workspace with the raw business revision filter.
    pub fn business(theme: Theme) -> Self {
        Self::with_view(theme, true)
    }
    pub(crate) fn business_catalog_with_capacity(
        theme: Theme,
        capacity: std::num::NonZeroUsize,
    ) -> Self {
        let mut app = Self::business(theme);
        app.catalog = Some(crate::business_catalog::Catalog::with_capacity(capacity));
        app
    }
    fn with_view(theme: Theme, business: bool) -> Self {
        let request = PageRequest {
            kind: LogKind::Raw,
            expected: None,
            after: None,
            query: if business {
                BUSINESS.into()
            } else {
                String::new()
            },
        };
        Self {
            policy: kyubi_adapter_contract::configuration::InspectionPolicy::default(),
            business,
            catalog: None,
            pending: Some(Job::Page(request.clone())),
            request,
            page: None,
            selected: 0,
            wanted: None,
            history: Vec::new(),
            revision: 1,
            busy: false,
            reading_page: false,
            follow: false,
            observed: None,
            error: None,
            help: false,
            details: false,
            scroll: 0,
            link: 0,
            editing: None,
            theme,
        }
    }
    /// Whether printable keys belong to the filter rather than global shortcuts.
    pub fn text_entry(&self) -> bool {
        self.editing.is_some()
    }
    fn queue(&mut self, job: Job) {
        self.revision = self.revision.wrapping_add(1);
        self.pending = Some(job);
        self.error = None;
    }
    /// One-slot dispatch; old responses cannot replace a newer requested page.
    pub fn take_work(&mut self) -> Option<(u64, Job)> {
        if self.busy {
            return None;
        }
        let job = self.pending.take()?;
        self.busy = true;
        self.reading_page = matches!(job, Job::Page(_));
        Some((self.revision, job))
    }
    /// Apply a bounded completed read; preserve old rows on error but label them explicitly.
    pub fn receive(&mut self, generation: u64, result: Result<Reply, InspectError>) {
        self.busy = false;
        self.reading_page = false;
        if generation != self.revision {
            return;
        }
        match result {
            Err(e) => {
                if let Some(catalog) = &mut self.catalog {
                    catalog.loading = false;
                }
                self.error = Some(e.to_string());
                self.follow = false;
            }
            Ok(Reply::Head(head)) => {
                self.observed = head;
                if self
                    .page
                    .as_ref()
                    .is_some_and(|p| p.head.is_some_and(|old| head.is_none_or(|now| now < old)))
                {
                    self.error = Some(
                        "Head moved backwards or is unavailable; refresh before continuing.".into(),
                    );
                    self.follow = false;
                } else if self.follow
                    && self
                        .page
                        .as_ref()
                        .is_some_and(|p| head.is_some_and(|h| p.through.is_none_or(|at| h > at)))
                {
                    self.next();
                }
            }
            Ok(Reply::Page(page)) => {
                if page.records.len() > self.policy.page_records.get() {
                    self.error = Some("Read failed: provider exceeded page limit".into());
                    self.follow = false;
                    return;
                }
                if let Some(catalog) = &mut self.catalog
                    && catalog.visible
                {
                    if catalog.accept(&page) && page.through > self.request.after {
                        self.request.after = page.through;
                        self.queue(Job::Page(self.request.clone()));
                    } else {
                        catalog.loading = false;
                    }
                    return;
                }
                if let Some(wanted) = self.wanted
                    && !page.records.iter().any(|r| r.reference.seq == wanted)
                {
                    self.error = Some(format!(
                        "Unavailable: referenced record {wanted} is not present; old page retained."
                    ));
                    self.follow = false;
                    return;
                }
                // A Business page should start at a match, even when the raw
                // WAL contains several scan windows of telemetry in between.
                if self.business
                    && !self.request.query.is_empty()
                    && page.records.is_empty()
                    && page.more
                    && page.through > self.request.after
                {
                    self.request.after = page.through;
                    self.queue(Job::Page(self.request.clone()));
                    return;
                }
                self.selected = self
                    .wanted
                    .and_then(|id| page.records.iter().position(|r| r.reference.seq == id))
                    .unwrap_or_else(|| {
                        if self.follow {
                            page.records.len().saturating_sub(1)
                        } else {
                            0
                        }
                    });
                self.wanted = None;
                self.observed = page.head;
                self.page = Some(page);
                self.scroll = 0;
                self.link = 0;
            }
        }
    }
    /// Head-only polls do not move selection or accumulate received records.
    pub fn poll_head(&mut self) {
        if !self.busy && self.pending.is_none() && self.page.is_some() && self.error.is_none() {
            self.queue(Job::Head(self.request.kind));
        }
    }
    fn remember(&mut self) {
        if self.history.len() == 64 {
            self.history.remove(0);
        }
        self.history.push(Bookmark {
            request: self.request.clone(),
            selected: self.current().map(|r| r.reference.seq),
        });
    }
    fn current(&self) -> Option<&Evidence> {
        self.page.as_ref()?.records.get(self.selected)
    }
    fn next(&mut self) {
        if let Some(page) = &self.page {
            if !page.more
                && !self
                    .observed
                    .is_some_and(|head| page.through.is_none_or(|at| head > at))
            {
                return;
            }
            let after = page.through;
            self.remember();
            self.request.after = after;
            self.wanted = None;
            self.queue(Job::Page(self.request.clone()));
        }
    }
    fn back(&mut self) {
        if let Some(bookmark) = self.history.pop() {
            self.request = bookmark.request;
            self.wanted = bookmark.selected;
            self.queue(Job::Page(self.request.clone()));
        }
    }
    /// Follow a real typed reference; the backend must reject foreign chain identities.
    pub fn jump(&mut self, reference: RecordRef) {
        self.remember();
        self.follow = false;
        self.request = PageRequest {
            kind: reference.log.kind,
            expected: Some(reference.log),
            after: reference
                .seq
                .get()
                .checked_sub(1)
                .filter(|n| *n > 0)
                .and_then(|n| SeqId::new(n).ok()),
            query: String::new(),
        };
        self.wanted = Some(reference.seq);
        self.details = true;
        self.queue(Job::Page(self.request.clone()));
    }
    /// Handle read-only navigation. No write/approval operation exists here.
    pub fn key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if let Some(catalog) = &mut self.catalog {
            if catalog.visible {
                match key.code {
                    KeyCode::Char('r') => {
                        *catalog = crate::business_catalog::Catalog::default();
                        self.request.after = None;
                        self.queue(Job::Page(self.request.clone()));
                    }
                    KeyCode::Enter if !catalog.loading => {
                        if let Some(reference) = catalog.reference() {
                            catalog.visible = false;
                            catalog.loading = false;
                            self.jump(reference);
                        }
                    }
                    KeyCode::Char('w') if !catalog.loading => {
                        catalog.visible = false;
                        catalog.loading = false;
                        self.request = PageRequest {
                            kind: LogKind::Raw,
                            expected: None,
                            after: None,
                            query: BUSINESS.into(),
                        };
                        self.wanted = None;
                        self.queue(Job::Page(self.request.clone()));
                    }
                    _ => catalog.key(key.code),
                }
                return;
            }
            if key.code == KeyCode::Esc && self.editing.is_none() && !self.help {
                catalog.visible = true;
                self.details = false;
                self.wanted = None;
                self.page = None;
                self.pending = None;
                self.revision = self.revision.wrapping_add(1);
                self.error = None;
                self.request = PageRequest {
                    kind: LogKind::Raw,
                    expected: None,
                    after: None,
                    query: BUSINESS.into(),
                };
                return;
            }
        }
        if let Some(mut text) = self.editing.take() {
            match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let text =
                        if self.business && !text.split_whitespace().any(|term| term == BUSINESS) {
                            format!("{BUSINESS} {text}")
                        } else {
                            text
                        };
                    match Filter::parse_with_policy(&text, self.policy) {
                        Ok(_) => {
                            self.remember();
                            self.request.query = text;
                            self.request.after = None;
                            self.wanted = None;
                            self.queue(Job::Page(self.request.clone()));
                        }
                        Err(e) => {
                            self.error = Some(e.to_string());
                            self.editing = Some(text);
                        }
                    }
                }
                KeyCode::Backspace => {
                    text.pop();
                    self.editing = Some(text);
                }
                KeyCode::Char(c)
                    if !c.is_control()
                        && text.len() + c.len_utf8() <= self.policy.query_max_bytes.get() =>
                {
                    text.push(c);
                    self.editing = Some(text);
                }
                _ => self.editing = Some(text),
            }
            return;
        }
        if self.help {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help = false;
            }
            return;
        }
        match key.code {
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('w') => {
                self.remember();
                self.follow = false;
                self.details = false;
                self.scroll = 0;
                self.wanted = None;
                self.request = PageRequest {
                    kind: LogKind::Raw,
                    expected: None,
                    after: None,
                    query: self
                        .selected_resource()
                        .map(|r| format!("entity:{}", r.group.entity))
                        .unwrap_or_else(|| BUSINESS.into()),
                };
                self.queue(Job::Page(self.request.clone()));
            }
            KeyCode::Char('/') => {
                self.follow = false;
                self.editing = Some(self.request.query.clone());
            }
            KeyCode::Esc => self.details = false,
            KeyCode::Char('i') | KeyCode::Enter => {
                self.follow = false;
                self.details = !self.details;
                self.scroll = 0;
            }
            KeyCode::Char('f') => {
                self.follow = !self.follow;
                self.poll_head();
            }
            KeyCode::Char('r') => {
                self.wanted = self.current().map(|r| r.reference.seq);
                self.queue(Job::Page(self.request.clone()));
            }
            KeyCode::PageDown if !self.details => self.next(),
            KeyCode::PageUp | KeyCode::Backspace if !self.details => self.back(),
            KeyCode::Down | KeyCode::Char('j') => {
                self.follow = false;
                if self.details {
                    self.scroll = self.scroll.saturating_add(1);
                } else if let Some(page) = &self.page {
                    self.selected = (self.selected + 1).min(page.records.len().saturating_sub(1));
                    self.link = 0;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.follow = false;
                if self.details {
                    self.scroll = self.scroll.saturating_sub(1);
                } else {
                    self.selected = self.selected.saturating_sub(1);
                    self.link = 0;
                }
            }
            KeyCode::Left | KeyCode::Right if !self.business => {
                self.follow = false;
                self.remember();
                let kinds = [LogKind::Raw, LogKind::Mapping, LogKind::Write];
                let at = kinds
                    .iter()
                    .position(|k| *k == self.request.kind)
                    .unwrap_or(0);
                let at = if key.code == KeyCode::Right {
                    (at + 1) % 3
                } else {
                    (at + 2) % 3
                };
                self.request = PageRequest {
                    kind: kinds[at],
                    expected: None,
                    after: None,
                    query: String::new(),
                };
                self.wanted = None;
                self.queue(Job::Page(self.request.clone()));
            }
            KeyCode::Char('[') => self.link = self.link.saturating_sub(1),
            KeyCode::Char(']') => {
                self.link = (self.link + 1).min(
                    self.current()
                        .map_or(0, |r| r.links.len().saturating_sub(1)),
                )
            }
            KeyCode::Char('l') => {
                if let Some(reference) =
                    self.current().and_then(|r| r.links.get(self.link)).cloned()
                {
                    self.jump(reference);
                }
            }
            _ => {}
        }
    }
    /// Draw original source identities; there is no current-mapping overlay or whole-chain badge.
    pub fn render(&self, frame: &mut Frame) {
        let t = self.theme;
        if let Some(catalog) = &self.catalog
            && catalog.visible
        {
            catalog.render(frame, t, self.error.as_deref());
            return;
        }
        let area = frame.area();
        frame.render_widget(Block::default().style(t.surface()), area);
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .split(area);
        frame.render_widget(
            Paragraph::new(" Kyubi / Inspect / read only").style(t.bar()),
            rows[0],
        );
        let new = self
            .page
            .as_ref()
            .and_then(|p| Some(self.observed?.get().saturating_sub(p.head?.get())))
            .unwrap_or(0);
        let work_orders = self.is_resource_filter();
        let status = format!(
            "{} | {} | {} new records | {}",
            if work_orders {
                self.selected_resource()
                    .map(|r| r.resource.as_str())
                    .unwrap_or("Business revisions")
            } else if self.business {
                "Business revisions"
            } else {
                self.request.kind.as_str()
            },
            if self.follow { "Follow" } else { "Paused" },
            new,
            if self.busy { "Reading..." } else { "Ready" }
        );
        let note=self.error.clone().unwrap_or_else(||"Decoded envelopes only; full-chain verification not requested. Original source names.".into());
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(t.fit(&status, area.width as usize), t.heading()),
                Line::styled(
                    t.fit(&note, area.width as usize),
                    if self.error.is_some() {
                        t.failure()
                    } else {
                        t.dim()
                    },
                ),
                Line::raw(t.fit(
                    &format!(
                        "Filter: {}",
                        self.editing.as_deref().unwrap_or(&self.request.query)
                    ),
                    area.width as usize,
                )),
            ]),
            rows[1],
        );
        if area.width >= if self.business { 72 } else { 120 } {
            let columns =
                Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
                    .split(rows[2]);
            self.list(frame, columns[0]);
            self.detail(frame, columns[1]);
        } else {
            self.list(frame, rows[2]);
        }
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(
                    "w Selected resource  j/k select  PgDn/PgUp page  / filter",
                    t.bar(),
                ),
                Line::styled(
                    "f follow  r refresh  i details  [/] link  l open link  ? help  q quit",
                    t.bar(),
                ),
            ]),
            rows[3],
        );
        if self.details || self.help {
            let width = area.width.saturating_sub(4).min(110);
            let height = area.height.saturating_sub(4);
            let rect = Rect::new(
                area.x + (area.width - width) / 2,
                area.y + (area.height - height) / 2,
                width,
                height,
            );
            frame.render_widget(Clear, rect);
            if self.help {
                frame.render_widget(Paragraph::new(format!("PgDn next scanned page / PgUp previous\nLeft/Right raw / mapping / write\nw Selected resource; add a record ID to filter its revisions\n/ filter; Enter accept / Esc cancel\ndevice: channel: command: kind: entity: after: before:\nTime filters use local epoch milliseconds\nf follow; selection/inspection pauses follow\ni/Enter details; j/k scroll detail; Esc close\n[ and ] choose linked RecordRef; l follows\nBackspace returns after closing details\nr refresh; q exits through Configure guard\nNo repair, edits, writes or command approval.\nPayload preview limited to first {} bytes.", self.policy.payload_hex_preview_bytes)).wrap(Wrap {trim:false}).block(panel(" Inspect help ",t)),rect);
            } else {
                self.detail(frame, rect);
            }
        }
    }
    fn selected_resource(&self) -> Option<&BusinessPreview> {
        self.page
            .as_ref()?
            .records
            .get(self.selected)?
            .business
            .as_ref()
    }
    fn is_resource_filter(&self) -> bool {
        self.request.kind == LogKind::Raw
            && self
                .request
                .query
                .split_whitespace()
                .any(|term| term.starts_with("entity:"))
    }
    fn list(&self, frame: &mut Frame, area: Rect) {
        let t = self.theme;
        if self.reading_page || matches!(self.pending, Some(Job::Page(_))) {
            frame.render_widget(
                Paragraph::new(if self.business {
                    "Scanning the WAL for business records..."
                } else {
                    "Reading records from the WAL..."
                })
                .wrap(Wrap { trim: true })
                .block(panel(" Loading evidence ", t)),
                area,
            );
            return;
        }
        let title = self.page.as_ref().map_or_else(
            || " Sealed timeline / waiting ".into(),
            |p| {
                format!(
                    " {} / UTC time / at most {} matches ",
                    p.log, self.policy.page_records
                )
            },
        );
        let block = crate::presentation::panel(&title, t, !self.details);
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let mut lines = Vec::new();
        let work_orders = self.is_resource_filter();
        if let Some(page) = &self.page {
            let start = self.selected.saturating_sub(inside.height as usize / 2);
            for (i, row) in page
                .records
                .iter()
                .enumerate()
                .skip(start)
                .take(inside.height as usize)
            {
                let text = if self.business {
                    format!(
                        "{} #{} {}",
                        if i == self.selected { ">" } else { " " },
                        row.reference.seq,
                        row.summary
                    )
                } else {
                    format!(
                        "{} {:>7} {} {}{}",
                        if i == self.selected { ">" } else { " " },
                        row.reference.seq.get(),
                        row.at.map_or_else(
                            || "--:--:--".into(),
                            |t| {
                                let n = t.get().div_euclid(1000).rem_euclid(86400);
                                format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
                            }
                        ),
                        if work_orders {
                            String::new()
                        } else {
                            format!("{:<16} ", row.kind)
                        },
                        row.summary
                    )
                };
                lines.push(Line::styled(
                    t.row(&text, inside.width as usize),
                    if i == self.selected {
                        t.selection()
                    } else {
                        t.surface()
                    },
                ));
            }
            if lines.is_empty() {
                lines.push(Line::styled(
                    if page.more {
                        "No matches in scanned range; PgDn continues."
                    } else {
                        "No records match this page/filter."
                    },
                    t.dim(),
                ));
            }
        } else {
            lines.push(Line::styled(
                "No page loaded. Missing logs are not corruption.",
                t.dim(),
            ));
        }
        frame.render_widget(Paragraph::new(lines), inside);
    }
    fn detail(&self, frame: &mut Frame, area: Rect) {
        let t = self.theme;
        let block = crate::presentation::panel(
            if self.business {
                " Record context / Enter for details "
            } else {
                " Original evidence / j,k scroll "
            },
            t,
            self.details,
        );
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let mut text = String::new();
        if let Some(row) = self.current() {
            if self.business && !self.details {
                text.push_str(&format!("{}\n{}\n\n", row.summary, row.reference));
                for (key, value) in &row.details {
                    if matches!(
                        key.as_str(),
                        "Status" | "Subject" | "Scope" | "Instance" | "Entity kind" | "External ID"
                    ) {
                        text.push_str(&format!("{key}: {value}\n"));
                    }
                }
            } else {
                text.push_str(&format!(
                    "{}\nKind: {}\nLocal time ms: {:?}\nHash: {}\nPrevious: {}\n\n",
                    row.reference,
                    row.kind,
                    row.at.map(|t| t.get()),
                    row.hash,
                    row.previous
                ));
                for (key, value) in &row.details {
                    text.push_str(&format!("{key}: {value}\n"));
                }
                text.push_str(&format!(
                    "\nFields limited to {} UTF-8 bytes; payload is a preview.\nLinked evidence:\n",
                    self.policy.detail_text_max_bytes
                ));
                for (i, reference) in row.links.iter().enumerate() {
                    text.push_str(&format!(
                        "{} {}\n",
                        if i == self.link { ">" } else { " " },
                        reference
                    ));
                }
            }
        } else {
            text.push_str("No record selected.");
        }
        let safe: String = text
            .chars()
            .map(|c| if c.is_control() && c != '\n' { ' ' } else { c })
            .collect();
        frame.render_widget(
            Paragraph::new(
                safe.lines()
                    .map(|line| crate::presentation::detail(line, t))
                    .collect::<Vec<_>>(),
            )
            .wrap(Wrap { trim: false })
            .scroll((self.scroll, 0)),
            inside,
        );
    }
}
fn panel(title: &str, t: Theme) -> Block<'_> {
    crate::presentation::panel(title, t, false)
}
