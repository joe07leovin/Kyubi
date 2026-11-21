//! Application state and key handling for the mapping review TUI.

use std::path::PathBuf;
use std::time::SystemTime;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_context::mapping_confidence::Confidence;
use kyubi_context::mapping_diff::MappingChanges;
use kyubi_context::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_context::mapping_rules::MappingStatus;
use kyubi_context::ports::DraftSave;
use kyubi_context_contract::context_audit::MappingApply;
use kyubi_context_contract::context_audit::{MappingApplyError, MappingChange};
use kyubi_core::{ActorId, TimestampMs};

/// Which screen is currently displayed.
#[derive(Debug)]
pub enum Screen {
    /// The main list of mapping rows.
    List,
    /// Detail view for a single row.
    Detail {
        /// Index into the session's entries (not the sorted view).
        session_idx: usize,
        /// Which editable field is focused (0-based).
        field: usize,
        /// Whether the user is currently editing a field.
        editing: bool,
        /// The edit buffer for the current field.
        edit_buf: String,
    },
    /// The filter dialog overlay.
    Filter {
        /// Draft status filter.
        draft_status: Option<MappingStatus>,
        /// Draft confidence filter.
        draft_confidence: Option<Confidence>,
        /// Draft equipment class filter.
        draft_equipment: String,
        /// Draft filters keyed by pack-declared field names.
        draft_cells: Vec<(String, String)>,
        /// Draft text search filter.
        draft_text: String,
        /// Which field is focused (status, confidence, class, declared cells, text).
        field: usize,
    },
    /// A confirm dialog showing the apply diff text.
    Confirm {
        /// The rendered diff text.
        text: String,
    },
}

/// Action returned from key handling when a quit is requested.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// The user requested to quit.
    Quit,
}

/// The sorted index: maps sorted-view position to session entry index.
#[derive(Debug, Clone, Copy)]
pub struct SortedEntry {
    /// Index into `ReviewSession::entries()`.
    pub session_idx: usize,
}

/// Context from the `mapping review` command: the draft file and the write-back plumbing.
pub struct DraftContext {
    /// Hex digest of the stored mapping when the TUI opened, or `"none"`.
    pub open_digest: String,
    /// The draft file's mtime and size at open time (for the save guard).
    pub draft_meta: (Option<SystemTime>, u64),
    /// Path to the draft CSV.
    pub draft_path: PathBuf,
    /// Who is reviewing (for the history record).
    pub by: Option<String>,
    /// The `MappingApply` implementation.
    pub applier: Box<dyn MappingApply>,
    /// The `DraftSave` implementation.
    pub saver: Box<dyn DraftSave>,
}

/// No-op `MappingApply` used in the example and tests without a real store.
struct NoApply;

impl MappingApply for NoApply {
    fn apply(
        &self,
        _draft: &[u8],
        _open_digest: &str,
        _change: MappingChange,
    ) -> Result<usize, MappingApplyError> {
        Err(MappingApplyError::Other(
            "no mapping store configured (run `mapping review` from the CLI)".to_owned(),
        ))
    }
}

/// No-op `DraftSave` used in the example and tests without a real file.
struct NoSave;

impl DraftSave for NoSave {
    fn serialize(
        &self,
        _session: &ReviewSession,
    ) -> Result<kyubi_context::mapping_review::SerializedReview, String> {
        Err("no draft file configured (run `mapping review` from the CLI)".to_owned())
    }
}

/// Main application state.
pub struct App {
    /// The review session holding all rows and their answers.
    pub session: ReviewSession,
    /// The active filter.
    pub filter: ReviewFilter,
    /// The current screen.
    pub screen: Screen,
    /// Cursor position in the sorted+filtered view.
    pub list_cursor: usize,
    /// Scroll offset for the list.
    pub scroll_offset: usize,
    /// Visible list capacity, updated during layout.
    pub list_rows: usize,
    /// Whether to suppress ANSI colour (NO_COLOR env var).
    pub no_color: bool,
    /// Whether the terminal locale supports UTF-8 glyphs.
    pub utf8: bool,
    /// Contextual help is shown over the current screen.
    pub help_visible: bool,
    /// The current draft has been explicitly saved in this session.
    pub draft_saved: bool,
    /// Draft context: file path, open-time digest, save guard state, and the apply port.
    pub ctx: DraftContext,
    /// Status or error message shown in the status bar (replaces the default help text).
    pub status_message: Option<String>,
}

impl App {
    /// Creates a new [`App`] from a session, with no real draft file (example/test mode).
    pub fn new(session: ReviewSession) -> Self {
        Self::new_with_context(
            session,
            DraftContext {
                open_digest: "none".to_owned(),
                draft_meta: (None, 0),
                draft_path: PathBuf::from("draft.csv"),
                by: None,
                applier: Box::new(NoApply),
                saver: Box::new(NoSave),
            },
        )
    }

    /// Creates a new [`App`] with a full [`DraftContext`].
    pub fn new_with_context(session: ReviewSession, ctx: DraftContext) -> Self {
        let utf8 = crate::theme::utf8_locale();
        let no_color = std::env::var_os("NO_COLOR").is_some() || !utf8;
        Self {
            session,
            filter: ReviewFilter::default(),
            screen: Screen::List,
            list_cursor: 0,
            scroll_offset: 0,
            list_rows: 20,
            no_color,
            utf8,
            help_visible: false,
            draft_saved: false,
            ctx,
            status_message: None,
        }
    }

    /// Returns the sorted and filtered view as a list of session indices.
    pub fn sorted_view(&self) -> Vec<SortedEntry> {
        let mut pairs: Vec<(usize, usize)> = self
            .session
            .filtered(&self.filter)
            .into_iter()
            .map(|(idx, entry)| {
                let status_ord = match entry.answer.unwrap_or_else(|| {
                    MappingStatus::parse(&entry.row.status).unwrap_or(MappingStatus::Suggested)
                }) {
                    MappingStatus::Suggested => 0,
                    MappingStatus::Confirmed => 1,
                    MappingStatus::Ignore => 2,
                };
                let conf_ord = match Confidence::parse(&entry.row.confidence) {
                    Some(Confidence::Low) => 0,
                    Some(Confidence::Medium) => 1,
                    Some(Confidence::High) | None => 2,
                };
                (idx, status_ord * 10 + conf_ord)
            })
            .collect();
        pairs.sort_by_key(|&(_, key)| key);
        pairs
            .into_iter()
            .map(|(idx, _)| SortedEntry { session_idx: idx })
            .collect()
    }

    /// Handles a key event. Returns `Some(Action::Quit)` when the app should exit.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Action> {
        if self.help_visible {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help_visible = false;
            }
            return None;
        }
        // Help is the only added shortcut. In the detail edit buffer '?' remains text.
        if key.code == KeyCode::Char('?')
            && !matches!(self.screen, Screen::Detail { editing: true, .. })
        {
            self.help_visible = true;
            return None;
        }
        match &self.screen {
            Screen::List => self.handle_list_key(key),
            Screen::Detail { .. } => self.handle_detail_key(key),
            Screen::Filter { .. } => self.handle_filter_key(key),
            Screen::Confirm { .. } => self.handle_confirm_key(key),
        }
    }

    fn handle_list_key(&mut self, key: KeyEvent) -> Option<Action> {
        let view = self.sorted_view();
        let len = view.len();
        match key.code {
            KeyCode::Char('q') => return Some(Action::Quit),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Some(Action::Quit);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if len > 0 && self.list_cursor + 1 < len {
                    self.list_cursor += 1;
                    if self.list_cursor >= self.scroll_offset + self.list_rows {
                        self.scroll_offset = self.list_cursor + 1 - self.list_rows;
                    }
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.list_cursor > 0 {
                    self.list_cursor -= 1;
                    if self.list_cursor < self.scroll_offset {
                        self.scroll_offset = self.list_cursor;
                    }
                }
            }
            KeyCode::Enter => {
                if !view.is_empty() {
                    let session_idx = view[self.list_cursor].session_idx;
                    self.screen = Screen::Detail {
                        session_idx,
                        field: 0,
                        editing: false,
                        edit_buf: String::new(),
                    };
                }
            }
            KeyCode::Char('f') => {
                let filter = &self.filter;
                self.screen = Screen::Filter {
                    draft_status: filter.status,
                    draft_confidence: filter.confidence,
                    draft_equipment: filter.equipment_class.clone().unwrap_or_default(),
                    draft_cells: self
                        .session
                        .schema()
                        .edit_fields()
                        .iter()
                        .map(|name| {
                            (
                                name.clone(),
                                filter.cells.get(name).cloned().unwrap_or_default(),
                            )
                        })
                        .collect(),
                    draft_text: filter.text.clone().unwrap_or_default(),
                    field: 0,
                };
            }
            KeyCode::Char('/') => {
                let filter = &self.filter;
                self.screen = Screen::Filter {
                    draft_status: filter.status,
                    draft_confidence: filter.confidence,
                    draft_equipment: filter.equipment_class.clone().unwrap_or_default(),
                    draft_cells: self
                        .session
                        .schema()
                        .edit_fields()
                        .iter()
                        .map(|name| {
                            (
                                name.clone(),
                                filter.cells.get(name).cloned().unwrap_or_default(),
                            )
                        })
                        .collect(),
                    draft_text: filter.text.clone().unwrap_or_default(),
                    field: 3 + self.session.schema().edit_fields().len(),
                };
            }
            KeyCode::Char('y') if !view.is_empty() => {
                let idx = view[self.list_cursor].session_idx;
                self.session.answer(idx, MappingStatus::Confirmed);
                self.draft_saved = false;
                self.status_message = None;
            }
            KeyCode::Char('n') if !view.is_empty() => {
                let idx = view[self.list_cursor].session_idx;
                self.session.answer(idx, MappingStatus::Ignore);
                self.draft_saved = false;
                self.status_message = None;
            }
            KeyCode::Char('a') => {
                let snapshot = self.session.snapshot();
                let text = format_diff(&snapshot.changes, snapshot.mapped);
                self.screen = Screen::Confirm { text };
            }
            KeyCode::Char('s') => {
                self.save_draft();
            }
            _ => {}
        }
        None
    }

    /// The active pack owns editable names and labels.
    pub fn detail_editable(&self) -> Vec<(String, String)> {
        self.session
            .schema()
            .edit_fields()
            .iter()
            .map(|name| (self.session.schema().label(name).to_owned(), name.clone()))
            .collect()
    }

    fn handle_detail_key(&mut self, key: KeyEvent) -> Option<Action> {
        let fields = self.detail_editable();
        if let Screen::Detail {
            session_idx,
            field,
            editing,
            edit_buf,
        } = &mut self.screen
        {
            let n_fields = fields.len();
            if n_fields == 0 {
                return None;
            }
            *field = (*field).min(n_fields - 1);
            if *editing {
                match key.code {
                    KeyCode::Enter => {
                        let buf = edit_buf.clone();
                        let idx = *session_idx;
                        let f = *field;
                        let cell_name = fields[f].1.as_str();
                        if let Some(entry) = self.session.entries_mut().get_mut(idx) {
                            entry.row.set_cell(cell_name, buf);
                            self.draft_saved = false;
                        }
                        if let Screen::Detail {
                            editing, edit_buf, ..
                        } = &mut self.screen
                        {
                            *editing = false;
                            *edit_buf = String::new();
                        }
                    }
                    KeyCode::Esc => {
                        if let Screen::Detail {
                            editing, edit_buf, ..
                        } = &mut self.screen
                        {
                            *editing = false;
                            *edit_buf = String::new();
                        }
                    }
                    KeyCode::Backspace => {
                        edit_buf.pop();
                    }
                    KeyCode::Char(c) => {
                        edit_buf.push(c);
                    }
                    _ => {}
                }
                return None;
            }
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.screen = Screen::List;
                }
                KeyCode::Tab => {
                    *field = (*field + 1) % n_fields;
                }
                KeyCode::BackTab => {
                    *field = if *field == 0 {
                        n_fields - 1
                    } else {
                        *field - 1
                    };
                }
                KeyCode::Char('e') => {
                    let idx = *session_idx;
                    let f = *field;
                    let cell_name = fields[f].1.as_str();
                    let current = self
                        .session
                        .entries()
                        .get(idx)
                        .map(|e| e.row.cell(cell_name).to_owned())
                        .unwrap_or_default();
                    if let Screen::Detail {
                        editing, edit_buf, ..
                    } = &mut self.screen
                    {
                        *editing = true;
                        *edit_buf = current;
                    }
                }
                KeyCode::Char('y') => {
                    let idx = *session_idx;
                    self.session.answer(idx, MappingStatus::Confirmed);
                    self.draft_saved = false;
                }
                KeyCode::Char('n') => {
                    let idx = *session_idx;
                    self.session.answer(idx, MappingStatus::Ignore);
                    self.draft_saved = false;
                }
                _ => {}
            }
        }
        None
    }

    fn handle_filter_key(&mut self, key: KeyEvent) -> Option<Action> {
        if let Screen::Filter {
            draft_status,
            draft_confidence,
            draft_equipment,
            draft_cells,
            draft_text,
            field,
        } = &mut self.screen
        {
            let n_fields = 4 + draft_cells.len();
            match key.code {
                KeyCode::Esc => {
                    self.screen = Screen::List;
                    return None;
                }
                KeyCode::Enter => {
                    let new_filter = ReviewFilter {
                        status: *draft_status,
                        confidence: *draft_confidence,
                        equipment_class: if draft_equipment.is_empty() {
                            None
                        } else {
                            Some(draft_equipment.clone())
                        },
                        cells: draft_cells
                            .iter()
                            .filter(|(_, value)| !value.is_empty())
                            .cloned()
                            .collect(),
                        text: if draft_text.is_empty() {
                            None
                        } else {
                            Some(draft_text.clone())
                        },
                    };
                    self.filter = new_filter;
                    self.list_cursor = 0;
                    self.scroll_offset = 0;
                    self.screen = Screen::List;
                    return None;
                }
                KeyCode::Tab => {
                    *field = (*field + 1) % n_fields;
                }
                KeyCode::BackTab => {
                    *field = if *field == 0 {
                        n_fields - 1
                    } else {
                        *field - 1
                    };
                }
                KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') => match *field {
                    0 => {
                        *draft_status = cycle_status(*draft_status, key.code);
                    }
                    1 => {
                        *draft_confidence = cycle_confidence(*draft_confidence, key.code);
                    }
                    _ => {}
                },
                KeyCode::Backspace => {
                    if *field == 2 {
                        draft_equipment.pop();
                    } else if *field == n_fields - 1 {
                        draft_text.pop();
                    } else if let Some((_, value)) = field
                        .checked_sub(3)
                        .and_then(|index| draft_cells.get_mut(index))
                    {
                        value.pop();
                    }
                }
                KeyCode::Char(c) => {
                    if *field == 2 {
                        draft_equipment.push(c);
                    } else if *field == n_fields - 1 {
                        draft_text.push(c);
                    } else if let Some((_, value)) = field
                        .checked_sub(3)
                        .and_then(|index| draft_cells.get_mut(index))
                    {
                        value.push(c);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn handle_confirm_key(&mut self, key: KeyEvent) -> Option<Action> {
        match key.code {
            KeyCode::Char('y') => {
                self.do_apply();
                self.screen = Screen::List;
            }
            KeyCode::Char('n') | KeyCode::Esc => {
                self.screen = Screen::List;
            }
            _ => {}
        }
        None
    }

    /// Builds a `MappingChange` and calls the `MappingApply` port.
    pub fn do_apply(&mut self) {
        if self.session.counts().yes == 0 {
            self.status_message = Some("Nothing to apply".to_owned());
            return;
        }
        let prepared = match self.ctx.saver.serialize(&self.session) {
            Ok(prepared) => prepared,
            Err(e) => {
                self.status_message = Some(format!("cannot serialise draft: {e}"));
                return;
            }
        };
        if prepared.mapped == 0 {
            self.status_message = Some("Nothing to apply".to_owned());
            return;
        }
        let by = self
            .ctx
            .by
            .clone()
            .or_else(|| std::env::var("USER").ok())
            .or_else(|| std::env::var("USERNAME").ok())
            .unwrap_or_else(|| "unknown".to_owned());
        let actor = match ActorId::new(by) {
            Ok(a) => a,
            Err(e) => {
                self.status_message = Some(format!("invalid actor: {e}"));
                return;
            }
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let file = self
            .ctx
            .draft_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "draft.csv".to_owned());
        let change = prepared.change(actor, TimestampMs::new(now_ms), file);
        match self
            .ctx
            .applier
            .apply(&prepared.mapping, &self.ctx.open_digest, change)
        {
            Ok(n) => {
                self.status_message = Some(format!(
                    "Stored {n} tags mapped. Restart `kyubi run` to publish the new names."
                ));
            }
            Err(e) => {
                self.status_message = Some(format!("Apply failed: {e}"));
            }
        }
    }

    /// Writes the session's current answers back to the draft file.
    pub fn save_draft(&mut self) {
        let current = std::fs::metadata(&self.ctx.draft_path)
            .map(|m| (m.modified().ok(), m.len()))
            .unwrap_or((None, 0));
        let (recorded_mtime, recorded_size) = &self.ctx.draft_meta;
        if current.1 != *recorded_size || current.0 != *recorded_mtime {
            self.status_message = Some(format!(
                "Draft changed on disk (size: {} → {}); not saving to avoid overwriting.",
                recorded_size, current.1
            ));
            return;
        }
        let prepared = match self.ctx.saver.serialize(&self.session) {
            Ok(prepared) => prepared,
            Err(e) => {
                self.status_message = Some(format!("cannot serialise: {e}"));
                return;
            }
        };
        let tmp = self.ctx.draft_path.with_extension("csv.tmp");
        if let Err(e) = std::fs::write(&tmp, &prepared.draft) {
            self.status_message = Some(format!("cannot write temp file: {e}"));
            return;
        }
        if let Err(e) = std::fs::rename(&tmp, &self.ctx.draft_path) {
            self.status_message = Some(format!("cannot rename temp file: {e}"));
            return;
        }
        if let Ok(m) = std::fs::metadata(&self.ctx.draft_path) {
            self.ctx.draft_meta = (m.modified().ok(), m.len());
        }
        self.draft_saved = true;
        self.status_message = Some("Draft saved.".to_owned());
    }
}

/// Formats a diff for the confirm dialog (same information as `mapping import` prints).
pub fn format_diff(diff: &MappingChanges, mapped: usize) -> String {
    if mapped == 0 {
        return "0 rows would be mapped.\n\nNothing to apply".to_owned();
    }
    let mut out = format!(
        "{mapped} rows would be mapped.\n\nAdded ({}), Changed ({}), Removed ({}).\n\n",
        diff.added.len(),
        diff.changed.len(),
        diff.removed.len()
    );
    for t in &diff.added {
        out.push_str(&format!("+ {}\n", t.tag.address));
    }
    for t in &diff.changed {
        out.push_str(&format!("~ {}\n", t.tag.address));
    }
    for t in &diff.removed {
        out.push_str(&format!("- {}\n", t.tag.address));
    }
    if diff.is_empty() {
        out.push_str("No changes.\n");
    }
    out.push_str("\nApply? [y/n]");
    out
}

fn cycle_status(cur: Option<MappingStatus>, code: KeyCode) -> Option<MappingStatus> {
    let states: &[Option<MappingStatus>] = &[
        None,
        Some(MappingStatus::Suggested),
        Some(MappingStatus::Confirmed),
        Some(MappingStatus::Ignore),
    ];
    let idx = states.iter().position(|s| *s == cur).unwrap_or(0);
    let next = match code {
        KeyCode::Right | KeyCode::Char(' ') => (idx + 1) % states.len(),
        KeyCode::Left => {
            if idx == 0 {
                states.len() - 1
            } else {
                idx - 1
            }
        }
        _ => idx,
    };
    states[next]
}

fn cycle_confidence(cur: Option<Confidence>, code: KeyCode) -> Option<Confidence> {
    let states: &[Option<Confidence>] = &[
        None,
        Some(Confidence::High),
        Some(Confidence::Medium),
        Some(Confidence::Low),
    ];
    let idx = states.iter().position(|s| *s == cur).unwrap_or(0);
    let next = match code {
        KeyCode::Right | KeyCode::Char(' ') => (idx + 1) % states.len(),
        KeyCode::Left => {
            if idx == 0 {
                states.len() - 1
            } else {
                idx - 1
            }
        }
        _ => idx,
    };
    states[next]
}
