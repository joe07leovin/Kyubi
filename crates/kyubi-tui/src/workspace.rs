//! Connection-first controller. Domain changes delegate to MappingWorkspace.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use kyubi_context::mapping_asset::AssetKey;
use kyubi_context::mapping_review::ReviewFilter;
use kyubi_context::mapping_rules::MappingStatus;
use kyubi_context::mapping_workspace::{
    MappingWorkspace, RowField, SignalKey, WorkspaceConnection,
};
use kyubi_context::ports::{WorkspaceIo, WorkspaceReference, WorkspaceReferenceKind};

/// Selection and scroll state for a read-only Configure reference.
#[derive(Debug, Clone)]
pub struct ReferenceBrowser {
    pub(crate) kind: WorkspaceReferenceKind,
    pub(crate) data: Result<WorkspaceReference, String>,
    pub(crate) cursor: usize,
    pub(crate) scroll: u16,
}

impl ReferenceBrowser {
    pub(crate) fn selected_class(&self) -> Option<&str> {
        self.data
            .as_ref()
            .ok()?
            .entries
            .get(self.cursor)?
            .class
            .as_deref()
    }

    pub(crate) fn navigate(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.cursor = self.cursor.saturating_sub(1);
                self.scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.data.as_ref().map_or(0, |view| view.entries.len());
                self.cursor = self.cursor.saturating_add(1).min(len.saturating_sub(1));
                self.scroll = 0;
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            _ => {}
        }
    }
}

/// Overlay state; the connection/source/inspector panels remain underneath.
#[derive(Debug, Clone)]
pub enum Screen {
    /// Desired numeric policy editor.
    Settings(crate::settings_screen::SettingsScreen),
    /// Main workspace.
    Review,
    /// Adapter-declared connection setup, independent of vendor schemas.
    Setup(crate::connection_setup::SetupScreen),
    /// Configured storage paths, independent of the collector's runtime health.
    Storage {
        /// Effective paths captured when the panel opened.
        paths: Option<kyubi_core::ports::WorkspaceStoragePaths>,
        /// Filesystem result, or None while the worker is running.
        check: Option<Result<String, String>>,
    },
    /// Read-only connection preview.
    ConnectionPreview(ConnectionPreviewForm),
    /// Business connection preview and reviewed one-shot delivery.
    BusinessPreview(BusinessPreviewState),
    /// Read-only model or ontology browser.
    Reference(ReferenceBrowser),
    /// Full structured inspector, scrollable on small terminals.
    Inspector {
        /// Vertical scroll offset.
        scroll: u16,
    },
    /// Text search over source, place and equipment.
    Search(String),
    /// Quick collection/answer actions, or entry to the shared-field form.
    Bulk {
        /// Focused menu action.
        action: usize,
    },
    /// Confirm one quick action for the exact selected rows.
    BulkConfirm {
        /// Focused quick action (collection or answer).
        action: usize,
    },
    /// Stage several shared-field changes without touching the draft.
    BulkFields(crate::bulk_form::BulkForm),
    /// Confirm the frozen targets and before-values of the staged form.
    BulkFieldsConfirm {
        /// Form retained when returning from the preview.
        form: crate::bulk_form::BulkForm,
        /// Atomic domain preview.
        plan: kyubi_context::mapping_workspace::SharedEditPlan,
        /// Scroll offset.
        scroll: u16,
    },
    /// Edit one semantic cell, never its source address or answer.
    Edit {
        /// Stable source identity.
        key: SignalKey,
        /// Index into the semantic-field menu.
        field: usize,
        /// Pending semantic/shared value.
        value: String,
        /// Whether text entry has begun.
        editing: bool,
    },
    /// Validated whole-workspace revision preview.
    Apply {
        /// Validated revision preview including hidden rows.
        text: String,
        /// Vertical text offset.
        scroll: u16,
    },
    /// Pattern menu for the focused target equipment.
    Templates {
        /// Focused source anchors the full equipment identity.
        key: SignalKey,
        /// Saved pattern names; first menu action captures a new pattern.
        names: Vec<String>,
        /// Zero is capture; remaining entries choose an existing pattern.
        cursor: usize,
    },
    /// Explicit name entry for persisting reviewed roles.
    CaptureTemplate {
        /// Source equipment anchor.
        key: SignalKey,
        /// User-chosen pattern name.
        name: String,
    },
    /// Read-only proposal preview; acceptance keeps every target Not sure.
    TemplatePreview {
        /// Immutable domain proposal and expected before-rows.
        proposal: kyubi_context::mapping_template::TemplateProposal,
        /// Full field outcome list.
        text: String,
        /// Scroll offset.
        scroll: u16,
    },
    /// Scrollable validation/stale-base failure; there is no apply action.
    Problem {
        /// Full diagnostic including tags that would be lost.
        text: String,
        /// Vertical text offset.
        scroll: u16,
    },
    /// Unsaved draft exit guard.
    Quit,
}

/// Stages of the business preview and delivery workflow.
#[derive(Debug, Clone)]
pub enum BusinessPreviewState {
    /// Waiting for the first page.
    Previewing,
    /// First-page summary or adapter error.
    Previewed(Result<String, String>),
    /// Exact scope and destination for explicit confirmation.
    Review(String),
    /// Waiting for the confirmed traversal to finish.
    Delivering,
    /// Final result, which may require operator reconciliation.
    Delivered(Result<String, String>),
}

/// Unsaved connection preview form.
#[derive(Debug, Clone, Default)]
pub struct ConnectionPreviewForm {
    pub(crate) draft: kyubi_core::ports::ConnectionPreviewDraft,
    pub(crate) field: usize,
    pub(crate) pending: bool,
    pub(crate) result: Option<Result<String, String>>,
    pub(crate) review: Option<kyubi_core::ports::ConnectionReview>,
}

impl ConnectionPreviewForm {
    pub(crate) fn fields(&self) -> [(&'static str, &str); 3] {
        [
            ("Connection ID", &self.draft.id),
            ("Source endpoint", &self.draft.endpoint),
            ("PKI trust directory", &self.draft.trust_directory),
        ]
    }

    fn input(&mut self) -> Option<&mut String> {
        [
            &mut self.draft.id,
            &mut self.draft.endpoint,
            &mut self.draft.trust_directory,
        ]
        .into_iter()
        .nth(self.field)
    }
}

/// Labels and domain operations are intentionally separate from key bindings.
pub const BULK_ACTIONS: [&str; 6] = [
    "Enable collection",
    "Disable collection",
    "Mapping: Yes",
    "Mapping: No",
    "Mapping: Not sure",
    "Edit fields together...",
];
/// Workspace terminal controller; no source protocol or file serializer here.
pub struct WorkspaceApp {
    /// Shared draft, if resumed or discovered.
    pub draft: Option<MappingWorkspace>,
    /// Configured connections; their listing does not imply a live session.
    pub connections: Vec<WorkspaceConnection>,
    /// Focused configured connection index.
    pub connection: usize,
    /// Whether keyboard navigation targets the connections panel.
    pub connection_focus: bool,
    pub(crate) add_connection_focus: bool,
    pub(crate) add_connection_hit: Option<ratatui::layout::Rect>,
    /// Cursor within the filtered source rows.
    pub cursor: usize,
    /// First visible row, adjusted by the renderer.
    pub offset: usize,
    /// Page capacity from the current layout.
    pub page_rows: usize,
    /// Active filters; they never implicitly mutate the selected set.
    pub filter: ReviewFilter,
    /// Current overlay.
    pub screen: Screen,
    /// Contextual help overlay.
    pub help: bool,
    /// Metadata discovery is running; edits are paused until completion/cancel.
    pub busy: bool,
    /// Edits or discovery metadata have not been explicitly saved.
    pub dirty: bool,
    /// Latest success, validation failure or discovery summary.
    pub message: String,
    /// Suppress ANSI colours while retaining emphasis.
    pub no_color: bool,
    pub(crate) appearance_theme: crate::theme::Theme,
    /// Terminal supports UTF-8 decorations.
    pub utf8: bool,
    /// Inspector page, independent of selection and mapping decisions.
    pub inspector_tab: crate::workspace_inspector::InspectorTab,
    /// Optional Nerd Font glyphs, disabled by default.
    pub nerd_icons: bool,
    /// Connections successfully browsed in this session or represented by observed metadata.
    pub browsed: std::collections::BTreeSet<String>,
    /// Highlighted hierarchy node, independent of the signal cursor.
    pub tree_cursor: usize,
    /// First visible hierarchy row.
    pub tree_offset: usize,
    /// Exact hierarchy prefix limiting the signal list, never fuzzy text.
    pub scope: Option<Vec<String>>,
    /// Collapsed hierarchy branches, keyed by their complete parent path.
    pub collapsed: std::collections::BTreeSet<Vec<String>>,
    io: Box<dyn WorkspaceIo>,
}

impl WorkspaceApp {
    /// Resume once before terminal setup; loading a draft never starts collection.
    pub fn new(mut io: Box<dyn WorkspaceIo>) -> Self {
        let connections = io.connections();
        let (draft,message,dirty) = match io.resume() {
            Ok(Some(load)) => (Some(load.workspace),load.notice,!load.saved),
            Ok(None) => (None,"Choose a configured connection and press Enter to browse metadata. Collection is not running.".into(),false),
            Err(e) => (None,e,false),
        };
        let browsed = draft
            .as_ref()
            .map(|w| {
                w.catalog()
                    .iter()
                    .filter(|c| w.was_discovered(&SignalKey::of(c)))
                    .map(|c| c.device.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let (screen, message) = if let Some(candidate) = io.take_setup_draft() {
            match io.setup_adapters().and_then(|adapters| {
                crate::connection_setup::SetupScreen::from_draft(adapters, candidate)
            }) {
                Ok(form) => (
                    Screen::Setup(form),
                    format!("{message} Inactive adapter settings loaded; test before review."),
                ),
                Err(error) => (
                    Screen::Review,
                    format!("{message} Adapter candidate refused: {error}"),
                ),
            }
        } else {
            (Screen::Review, message)
        };
        let utf8 = crate::theme::utf8_locale();
        Self {
            connection_focus: draft.is_none(),
            add_connection_focus: false,
            add_connection_hit: None,
            draft,
            connections,
            connection: 0,
            cursor: 0,
            offset: 0,
            page_rows: 10,
            filter: ReviewFilter::default(),
            screen,
            help: false,
            busy: false,
            dirty,
            message,
            no_color: std::env::var_os("NO_COLOR").is_some() || !utf8,
            appearance_theme: crate::theme::Theme::new(false, utf8),
            utf8,
            inspector_tab: Default::default(),
            nerd_icons: std::env::var("KYUBI_NERD_FONT")
                .is_ok_and(|v| matches!(v.as_str(), "1" | "true")),
            browsed,
            tree_cursor: 0,
            tree_offset: 0,
            scope: None,
            collapsed: Default::default(),
            io,
        }
    }

    /// Poll one bounded worker result; never blocks on a network request.
    pub fn tick(&mut self) {
        if let Some(result) = self.io.poll() {
            self.busy = false;
            match result {
                Ok(load) => {
                    if let Some(c) = self.connections.get(self.connection) {
                        self.browsed.insert(c.id.to_string());
                    }
                    self.draft = Some(load.workspace);
                    self.message = load.notice;
                    self.dirty = !load.saved;
                    self.connection_focus = false;
                    self.cursor = 0;
                    self.offset = 0;
                }
                Err(e) => self.message = e,
            }
        }
        self.cursor = self.cursor.min(self.view().len().saturating_sub(1));
    }

    pub(crate) fn row_fields(&self) -> Vec<RowField> {
        self.draft
            .as_ref()
            .map_or_else(Vec::new, |draft| draft.row_fields())
    }

    pub(crate) fn poll_storage(&mut self) -> bool {
        if let Screen::Settings(form) = &mut self.screen {
            return form.poll(self.io.as_mut());
        }
        if let Some(result) = self.io.poll_storage_check()
            && let Screen::Storage { check, .. } = &mut self.screen
        {
            *check = Some(result);
            return true;
        }
        false
    }

    pub(crate) fn poll_connection_preview(&mut self) -> bool {
        if let Screen::Setup(form) = &mut self.screen {
            return form.poll(self.io.as_mut());
        }
        if let Some(result) = self.io.poll_setup_action() {
            self.message = match result {
                Ok(report) => report.summary,
                Err(error) => error,
            };
            return true;
        }
        if let Some(result) = self.io.poll_connection_preview()
            && let Screen::ConnectionPreview(form) = &mut self.screen
            && form.pending
        {
            form.pending = false;
            form.result = Some(result);
            return true;
        }
        false
    }

    pub(crate) fn poll_business_preview(&mut self) -> bool {
        let preview = self.io.poll_business_preview();
        let delivery = self.io.poll_business_delivery();
        if let Screen::BusinessPreview(status) = &mut self.screen
            && let Some(next) = match status {
                BusinessPreviewState::Previewing => preview.map(BusinessPreviewState::Previewed),
                BusinessPreviewState::Delivering => delivery.map(BusinessPreviewState::Delivered),
                _ => None,
            }
        {
            *status = next;
            return true;
        }
        false
    }
    /// Stable session indices matching current filters.
    pub fn view(&self) -> Vec<usize> {
        self.draft
            .as_ref()
            .map(|w| {
                w.review()
                    .filtered(&self.filter)
                    .iter()
                    .filter(|(_, e)| self.in_scope(&e.row))
                    .map(|(i, _)| *i)
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Focused row identity, unaffected by sorting/filter indices.
    pub fn current_key(&self) -> Option<SignalKey> {
        let index = *self.view().get(self.cursor)?;
        SignalKey::of_row(&self.draft.as_ref()?.review().entries()[index].row).ok()
    }
    /// Number of explicitly selected rows outside the visible filter.
    pub fn hidden_selection(&self) -> usize {
        let Some(w) = &self.draft else { return 0 };
        let visible = self
            .view()
            .iter()
            .filter_map(|i| SignalKey::of_row(&w.review().entries()[*i].row).ok())
            .filter(|key| w.selected().contains(key))
            .count();
        w.selected().len().saturating_sub(visible)
    }
    /// Save only; this does not apply or start a collector.
    fn save(&mut self) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        match self.io.save(draft) {
            Ok(()) => {
                self.dirty = false;
                self.message =
                    "Draft saved; nothing activated. [a] previews the combined revision.".into();
                true
            }
            Err(e) => {
                self.message = e;
                false
            }
        }
    }
    pub(crate) fn start_browse(&mut self) {
        if self.busy {
            self.io.cancel();
            self.busy = false;
            self.message =
                "Previous browse cancelled. Press Enter/r again to start a new discovery.".into();
            return;
        }
        if let Some(connection) = self.connections.get(self.connection) {
            match self.io.browse(&connection.id, self.draft.clone()) {
                Ok(()) => {
                    self.busy = true;
                    self.message = format!(
                        "Browsing {} metadata (configured network budget). Esc cancels. Edits paused; no live values.",
                        connection.id
                    )
                }
                Err(e) => self.message = e,
            }
        }
    }

    /// Returns true only after an explicit, guarded quit. Old CSV review keys
    /// remain independent in App; these bindings affect workspace open only.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if self.help {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help = false;
            }
            return false;
        }
        if key.code == KeyCode::Char('?')
            && !matches!(
                self.screen,
                Screen::Storage { .. }
                    | Screen::Setup(_)
                    | Screen::ConnectionPreview(_)
                    | Screen::BusinessPreview(_)
                    | Screen::Search(_)
                    | Screen::CaptureTemplate { .. }
                    | Screen::BulkFields(crate::bulk_form::BulkForm { editing: true, .. })
                    | Screen::Edit { editing: true, .. }
            )
        {
            self.help = true;
            return false;
        }
        if self.busy && key.code == KeyCode::Esc {
            self.io.cancel();
            self.busy = false;
            self.message = "Browse cancelled; previous draft unchanged.".into();
            return false;
        }
        if self.busy
            && !self.connection_focus
            && matches!(
                key.code,
                KeyCode::Enter
                    | KeyCode::Char(
                        'b' | 't' | 'y' | 'n' | 'u' | 's' | 'a' | ' ' | '*' | 'c' | 'g' | 'e'
                    )
            )
        {
            self.message =
                "Browse in progress; Esc cancels. Edits and selection are paused.".into();
            return false;
        }
        let screen = std::mem::replace(&mut self.screen, Screen::Review);
        match screen {
            Screen::Settings(mut form) => {
                if !form.key(key, self.io.as_mut()) {
                    self.screen = Screen::Settings(form);
                }
            }
            Screen::BusinessPreview(mut status) => {
                use BusinessPreviewState::*;
                match (&status, key.code) {
                    (Delivering, _) => {}
                    (_, KeyCode::Esc) => return false,
                    (Review(_), KeyCode::Char('y')) => {
                        status = match self.io.start_business_delivery() {
                            Ok(()) => Delivering,
                            Err(error) => Delivered(Err(error)),
                        };
                    }
                    (Previewed(Ok(_)), KeyCode::Char('d')) => {
                        status = match self.io.review_business_delivery() {
                            Ok(review) => Review(review),
                            Err(error) => Previewed(Err(error)),
                        };
                    }
                    (Previewed(_) | Delivered(_), KeyCode::Char('r')) => {
                        status = self.start_business_preview();
                    }
                    _ => {}
                }
                self.screen = Screen::BusinessPreview(status);
            }
            Screen::Setup(mut form) => {
                let source = (form.preserves_selection() && !self.connection_focus)
                    .then(|| self.current_key())
                    .flatten();
                if form.key(key, self.io.as_mut(), &mut self.message, self.dirty) {
                    self.connections = self.io.connections();
                    if form.did_configure() {
                        match self.io.resume() {
                            Ok(load) => {
                                self.dirty = load.as_ref().is_some_and(|load| !load.saved);
                                self.draft = load.map(|load| load.workspace);
                                if let Some(source) = source {
                                    self.connection_focus = false;
                                    self.cursor = self
                                        .view()
                                        .iter()
                                        .position(|index| {
                                            self.draft
                                                .as_ref()
                                                .and_then(|draft| {
                                                    SignalKey::of_row(
                                                        &draft.review().entries()[*index].row,
                                                    )
                                                    .ok()
                                                })
                                                .as_ref()
                                                == Some(&source)
                                        })
                                        .unwrap_or(0);
                                } else {
                                    self.connection = self.connections.len().saturating_sub(1);
                                    self.connection_focus = true;
                                    if let Some(connection) = self.connections.get(self.connection)
                                    {
                                        self.tree_cursor = self
                                            .tree()
                                            .iter()
                                            .position(|node| {
                                                node.path.len() == 1
                                                    && node.path[0] == connection.id.as_str()
                                            })
                                            .unwrap_or(0);
                                    }
                                }
                            }
                            Err(error) => self
                                .message
                                .push_str(&format!(" Retained draft refresh: {error}")),
                        }
                    }
                } else {
                    self.screen = Screen::Setup(form);
                }
            }
            Screen::ConnectionPreview(mut form) => {
                if let Some(review) = &form.review {
                    match key.code {
                        KeyCode::Esc => form.review = None,
                        KeyCode::Char('y') => {
                            match self
                                .io
                                .confirm_first_connection(&form.draft, &review.digest)
                            {
                                Ok(message) => {
                                    self.connections = self.io.connections();
                                    self.message = message;
                                    return false;
                                }
                                Err(error) => {
                                    form.review = None;
                                    form.result = Some(Err(error));
                                }
                            }
                        }
                        _ => {}
                    }
                    self.screen = Screen::ConnectionPreview(form);
                    return false;
                }
                if key.code == KeyCode::Esc {
                    return false;
                }
                if !form.pending {
                    match key.code {
                        KeyCode::Tab | KeyCode::Down => {
                            form.field = (form.field + 1) % form.fields().len();
                        }
                        KeyCode::BackTab | KeyCode::Up => {
                            form.field = form
                                .field
                                .checked_sub(1)
                                .unwrap_or_else(|| form.fields().len().saturating_sub(1));
                        }
                        KeyCode::Enter => match self.io.start_connection_preview(&form.draft) {
                            Ok(()) => {
                                form.pending = true;
                                form.result = None;
                            }
                            Err(error) => form.result = Some(Err(error)),
                        },
                        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            form.result = Some(self.io.save_connection_proposal(&form.draft));
                        }
                        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if self.draft.is_some() || self.dirty {
                                form.result = Some(Err("Resolve the existing review draft before configuring a first connection.".into()));
                            } else {
                                match self.io.review_first_connection(&form.draft) {
                                    Ok(review) => form.review = Some(review),
                                    Err(error) => form.result = Some(Err(error)),
                                }
                            }
                        }
                        KeyCode::Backspace => {
                            if let Some(input) = form.input() {
                                input.pop();
                                form.result = None;
                            }
                        }
                        KeyCode::Char(ch)
                            if !key
                                .modifiers
                                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                        {
                            if let Some(input) = form.input() {
                                input.push(ch);
                                form.result = None;
                            }
                        }
                        _ => {}
                    }
                }
                self.screen = Screen::ConnectionPreview(form);
            }
            Screen::Storage { paths, mut check } => {
                if key.code == KeyCode::Char('r') {
                    check = self.io.start_storage_check().err().map(Err);
                }
                if !matches!(key.code, KeyCode::Esc | KeyCode::Char('S' | 'q')) {
                    self.screen = Screen::Storage { paths, check };
                }
            }
            Screen::Reference(mut view) => {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return false,
                    KeyCode::Char('m') => {
                        self.open_reference(WorkspaceReferenceKind::Model, None);
                        return false;
                    }
                    KeyCode::Char('o') => {
                        self.open_reference(WorkspaceReferenceKind::Ontology, None);
                        return false;
                    }
                    KeyCode::Enter if view.kind == WorkspaceReferenceKind::Model => {
                        if let Some(class) = view.selected_class() {
                            self.open_reference(WorkspaceReferenceKind::Ontology, Some(class));
                            return false;
                        }
                    }
                    _ => view.navigate(key.code),
                }
                self.screen = Screen::Reference(view);
            }
            Screen::Inspector { mut scroll } => match key.code {
                KeyCode::Left | KeyCode::Char('[') => {
                    self.inspector_tab = self.inspector_tab.previous();
                    self.screen = Screen::Inspector { scroll: 0 };
                }
                KeyCode::Right | KeyCode::Char(']') => {
                    self.inspector_tab = self.inspector_tab.next();
                    self.screen = Screen::Inspector { scroll: 0 };
                }
                KeyCode::Esc | KeyCode::Char('i') => {}
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.screen = Screen::Inspector { scroll };
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.screen = Screen::Inspector { scroll };
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.screen = Screen::Inspector { scroll };
                }
                _ => self.screen = Screen::Inspector { scroll },
            },
            Screen::Review => return self.review_key(key),
            Screen::Search(mut value) => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    self.filter.text = (!value.is_empty()).then_some(value);
                    self.cursor = 0;
                    self.offset = 0;
                }
                KeyCode::Backspace => {
                    value.pop();
                    self.screen = Screen::Search(value)
                }
                KeyCode::Char(c) => {
                    value.push(c);
                    self.screen = Screen::Search(value)
                }
                _ => self.screen = Screen::Search(value),
            },
            Screen::Bulk { mut action } => {
                match key.code {
                    KeyCode::Esc => return false,
                    KeyCode::Up => action = action.saturating_sub(1),
                    KeyCode::Down => action = (action + 1).min(BULK_ACTIONS.len() - 1),
                    KeyCode::Enter => {
                        self.screen = if action == 5 {
                            Screen::BulkFields(crate::bulk_form::BulkForm::new(
                                self.draft
                                    .as_ref()
                                    .map_or_else(Vec::new, |draft| draft.shared_fields()),
                            ))
                        } else {
                            Screen::BulkConfirm { action }
                        };
                        return false;
                    }
                    _ => {}
                }
                self.screen = Screen::Bulk { action };
            }
            Screen::BulkConfirm { action } => match key.code {
                KeyCode::Char('y') => {
                    if let Some(w) = &mut self.draft {
                        let count = match action {
                            0 => w.collect_selected(true),
                            1 => w.collect_selected(false),
                            2 => w.answer_selected(MappingStatus::Confirmed),
                            3 => w.answer_selected(MappingStatus::Ignore),
                            4 => w.answer_selected(MappingStatus::Suggested),
                            _ => 0,
                        };
                        self.dirty |= count > 0;
                        self.message = format!(
                            "{} on {count} selected signals. Save retains the draft; apply activates it.",
                            BULK_ACTIONS[action.min(4)]
                        );
                    }
                }
                KeyCode::Esc | KeyCode::Char('n') => {}
                _ => self.screen = Screen::BulkConfirm { action },
            },
            Screen::BulkFields(form) => self.bulk_form_key(key, form),
            Screen::BulkFieldsConfirm {
                form,
                plan,
                mut scroll,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('n') => self.screen = Screen::BulkFields(form),
                KeyCode::Char('y') => {
                    if let Some(w) = &mut self.draft {
                        match w.accept_shared_edits(&plan) {
                            Ok(count) => {
                                self.dirty |= count > 0;
                                self.message = format!(
                                    "Shared fields updated on {count} signals. Answers and collection unchanged. s saves; a previews activation."
                                );
                            }
                            Err(error) => {
                                self.message = error.to_string();
                                self.screen = Screen::BulkFields(form);
                            }
                        }
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.screen = Screen::BulkFieldsConfirm { form, plan, scroll };
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.screen = Screen::BulkFieldsConfirm { form, plan, scroll };
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.screen = Screen::BulkFieldsConfirm { form, plan, scroll };
                }
                _ => self.screen = Screen::BulkFieldsConfirm { form, plan, scroll },
            },
            Screen::Edit {
                key: identity,
                mut field,
                mut value,
                mut editing,
            } => {
                let fields = self.row_fields();
                if fields.is_empty() {
                    self.message = "No editable fields are declared by the active schema.".into();
                    return false;
                }
                field = field.min(fields.len() - 1);
                match key.code {
                    KeyCode::Esc => return false,
                    KeyCode::Up if !editing => field = field.saturating_sub(1),
                    KeyCode::Down | KeyCode::Tab if !editing => field = (field + 1) % fields.len(),
                    KeyCode::Char('e') | KeyCode::Enter if !editing => {
                        editing = true;
                        value = self
                            .draft
                            .as_ref()
                            .and_then(|w| {
                                w.review().entries().iter().find(|e| {
                                    SignalKey::of_row(&e.row).ok().as_ref() == Some(&identity)
                                })
                            })
                            .map(|e| e.row.cell(fields[field].column()).to_owned())
                            .unwrap_or_default();
                    }
                    KeyCode::Enter => {
                        if let Some(w) = &mut self.draft {
                            match w.edit_row(&identity, fields[field].clone(), &value) {
                                Ok(()) => {
                                    self.dirty = true;
                                    self.message="Semantic field edited; answer unchanged. Apply performs shared validation.".into()
                                }
                                Err(e) => self.message = e.to_string(),
                            }
                        }
                        return false;
                    }
                    KeyCode::Backspace if editing => {
                        value.pop();
                    }
                    KeyCode::Char(c) if editing => value.push(c),
                    _ => {}
                }
                self.screen = Screen::Edit {
                    key: identity,
                    field,
                    value,
                    editing,
                };
            }
            Screen::Apply { text, mut scroll } => match key.code {
                KeyCode::Esc | KeyCode::Char('n') => {}
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.screen = Screen::Apply { text, scroll };
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.screen = Screen::Apply { text, scroll };
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.screen = Screen::Apply { text, scroll };
                }
                KeyCode::Char('y') => {
                    if let Some(w) = &self.draft {
                        match self.io.apply(w) {
                            Ok(load) => {
                                self.message = load.notice;
                                self.draft = Some(load.workspace);
                                self.dirty = !load.saved;
                            }
                            Err(e) => {
                                self.message = "Apply refused; draft edits retained.".into();
                                self.screen = Screen::Problem { text: e, scroll: 0 };
                            }
                        }
                    }
                }
                _ => self.screen = Screen::Apply { text, scroll },
            },
            Screen::Templates {
                key: identity,
                names,
                mut cursor,
            } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Up => {
                    cursor = cursor.saturating_sub(1);
                    self.screen = Screen::Templates {
                        key: identity,
                        names,
                        cursor,
                    };
                }
                KeyCode::Down => {
                    cursor = (cursor + 1).min(names.len());
                    self.screen = Screen::Templates {
                        key: identity,
                        names,
                        cursor,
                    };
                }
                KeyCode::Enter => {
                    if cursor == 0 {
                        self.screen = Screen::CaptureTemplate {
                            key: identity,
                            name: String::new(),
                        };
                    } else if let Some(w) = &self.draft {
                        match self.io.propose_template(w, &identity, &names[cursor - 1]) {
                            Ok(proposal) => {
                                let text = template_text(&proposal);
                                self.screen = Screen::TemplatePreview {
                                    proposal,
                                    text,
                                    scroll: 0,
                                };
                            }
                            Err(e) => self.screen = Screen::Problem { text: e, scroll: 0 },
                        }
                    }
                }
                _ => {
                    self.screen = Screen::Templates {
                        key: identity,
                        names,
                        cursor,
                    }
                }
            },
            Screen::CaptureTemplate {
                key: identity,
                mut name,
            } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Backspace => {
                    name.pop();
                    self.screen = Screen::CaptureTemplate {
                        key: identity,
                        name,
                    };
                }
                KeyCode::Char(c) => {
                    name.push(c);
                    self.screen = Screen::CaptureTemplate {
                        key: identity,
                        name,
                    };
                }
                KeyCode::Enter => {
                    if let Some(w) = &self.draft {
                        match self.io.capture_template(w, &identity, &name) {
                            Ok(()) => {
                                self.message = format!(
                                    "Reviewed pattern {name} stored separately. No mapping applied."
                                )
                            }
                            Err(e) => self.screen = Screen::Problem { text: e, scroll: 0 },
                        }
                    }
                }
                _ => {
                    self.screen = Screen::CaptureTemplate {
                        key: identity,
                        name,
                    }
                }
            },
            Screen::TemplatePreview {
                proposal,
                text,
                mut scroll,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('n') => {}
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.screen = Screen::TemplatePreview {
                        proposal,
                        text,
                        scroll,
                    };
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.screen = Screen::TemplatePreview {
                        proposal,
                        text,
                        scroll,
                    };
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.screen = Screen::TemplatePreview {
                        proposal,
                        text,
                        scroll,
                    };
                }
                KeyCode::Char('y') => {
                    if let Some(w) = &mut self.draft {
                        match w.accept_template(&proposal) {
                            Ok(count) => {
                                self.dirty |= count > 0;
                                self.message = format!(
                                    "{count} semantic proposals accepted as Not sure. Review before Yes; collection unchanged."
                                );
                            }
                            Err(e) => {
                                self.screen = Screen::Problem {
                                    text: e.to_string(),
                                    scroll: 0,
                                }
                            }
                        }
                    }
                }
                _ => {
                    self.screen = Screen::TemplatePreview {
                        proposal,
                        text,
                        scroll,
                    }
                }
            },
            Screen::Problem { text, mut scroll } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {}
                KeyCode::Down | KeyCode::Char('j') => {
                    scroll = scroll.saturating_add(1);
                    self.screen = Screen::Problem { text, scroll };
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    scroll = scroll.saturating_sub(1);
                    self.screen = Screen::Problem { text, scroll };
                }
                KeyCode::PageDown => {
                    scroll = scroll.saturating_add(10);
                    self.screen = Screen::Problem { text, scroll };
                }
                _ => self.screen = Screen::Problem { text, scroll },
            },
            Screen::Quit => match key.code {
                KeyCode::Char('s') => {
                    if self.save() {
                        self.io.cancel();
                        return true;
                    }
                    self.screen = Screen::Quit;
                }
                KeyCode::Char('d') => {
                    self.io.cancel();
                    return true;
                }
                KeyCode::Esc => {}
                _ => self.screen = Screen::Quit,
            },
        }
        false
    }

    pub(crate) fn reference(
        &self,
        kind: WorkspaceReferenceKind,
        class: Option<&str>,
    ) -> ReferenceBrowser {
        let data = self.io.reference(kind).and_then(|view| {
            if let Some(class) = class
                && !view.entries.iter().any(|entry| entry.label == class)
            {
                return Err(format!(
                    "Class {class} is absent from the configured ontology."
                ));
            }
            Ok(view)
        });
        let cursor = class
            .and_then(|class| {
                data.as_ref()
                    .ok()?
                    .entries
                    .iter()
                    .position(|entry| entry.label == class)
            })
            .unwrap_or(0);
        ReferenceBrowser {
            kind,
            data,
            cursor,
            scroll: 0,
        }
    }

    fn open_reference(&mut self, kind: WorkspaceReferenceKind, class: Option<&str>) {
        self.screen = Screen::Reference(self.reference(kind, class));
    }

    fn start_business_preview(&mut self) -> BusinessPreviewState {
        match self.io.start_business_preview() {
            Ok(()) => BusinessPreviewState::Previewing,
            Err(error) => BusinessPreviewState::Previewed(Err(error)),
        }
    }

    /// Configure mouse input uses only current visible hit targets and normal actions.
    pub fn mouse(&mut self, event: MouseEvent) -> bool {
        if self.help {
            return false;
        }
        let key = if let Screen::Setup(form) = &mut self.screen {
            form.mouse_key(event)
        } else if matches!(self.screen, Screen::Review)
            && event.kind == MouseEventKind::Down(MouseButton::Left)
            && self.add_connection_hit.is_some_and(|rect| {
                rect.contains(ratatui::layout::Position::new(event.column, event.row))
            })
        {
            Some(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE))
        } else {
            None
        };
        key.is_some_and(|key| self.key(key))
    }
    fn review_key(&mut self, mut key: KeyEvent) -> bool {
        if key.code == KeyCode::BackTab {
            self.add_connection_focus = !self.add_connection_focus;
            return false;
        }
        if self.add_connection_focus {
            if key.code == KeyCode::Enter {
                key.code = KeyCode::Char('A');
            } else if key.code == KeyCode::Tab || key.code == KeyCode::Esc {
                self.add_connection_focus = false;
                return false;
            }
            self.add_connection_focus = false;
        }
        if key.code == KeyCode::Char('g') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.screen = Screen::Settings(crate::settings_screen::SettingsScreen::new(
                self.io.as_mut(),
            ));
            return false;
        }
        if key.code == KeyCode::Char('B') {
            self.screen = Screen::BusinessPreview(self.start_business_preview());
            return false;
        }
        if key.code == KeyCode::Char('A') {
            if let Err(text) = self.io.reset_setup() {
                self.screen = Screen::Problem { text, scroll: 0 };
                return false;
            }
            let adapters = match self.io.setup_adapters() {
                Ok(adapters) => adapters,
                Err(text) => {
                    self.screen = Screen::Problem { text, scroll: 0 };
                    return false;
                }
            };
            self.screen = if adapters.is_empty() {
                Screen::ConnectionPreview(ConnectionPreviewForm::default())
            } else {
                Screen::Setup(crate::connection_setup::SetupScreen::new(adapters))
            };
            return false;
        }
        if key.code == KeyCode::Char('P') {
            let result=self.io.reset_setup().and_then(|()|self.io.component_settings()).and_then(|owners| {
                if owners.is_empty() {Err("No component settings owners are available; this does not install an adapter".into())}
                else {Ok(crate::connection_setup::SetupScreen::for_components(owners))}
            });
            self.screen = match result {
                Ok(form) => Screen::Setup(form),
                Err(text) => Screen::Problem { text, scroll: 0 },
            };
            return false;
        }
        if key.code == KeyCode::Char('e') && key.modifiers.contains(KeyModifiers::CONTROL) {
            let result = if self.connection_focus {
                Err(
                    "Focus a signal first with Tab, then use Ctrl+E for its source settings"
                        .to_owned(),
                )
            } else {
                self.current_key()
                    .ok_or_else(|| "Choose a signal first".to_owned())
                    .and_then(|source| self.io.edit_source_settings(&source))
                    .and_then(crate::connection_setup::SetupScreen::for_source)
            };
            self.screen = match result {
                Ok(form) => Screen::Setup(form),
                Err(text) => Screen::Problem { text, scroll: 0 },
            };
            return false;
        }
        if key.code == KeyCode::Char('E') {
            let result = self
                .connections
                .get(self.connection)
                .ok_or_else(|| "Choose a connection first".to_owned())
                .and_then(|connection| self.io.edit_connection_settings(&connection.id))
                .and_then(|(draft, immutable)| {
                    crate::connection_setup::SetupScreen::for_edit(
                        self.io.setup_adapters()?,
                        draft,
                        immutable,
                    )
                });
            self.screen = match result {
                Ok(form) => Screen::Setup(form),
                Err(text) => Screen::Problem { text, scroll: 0 },
            };
            return false;
        }
        if key.code == KeyCode::Char('S') {
            self.screen = Screen::Storage {
                paths: self.io.storage_paths(),
                check: self.io.start_storage_check().err().map(Err),
            };
            return false;
        }
        if key.code == KeyCode::Char('q')
            || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            if self.io.setup_action_busy() {
                self.message="Wait for approved local preparation to finish before quitting; no action is retried automatically.".into();
                return false;
            }
            if self.dirty {
                self.screen = Screen::Quit;
                return false;
            }
            self.io.cancel();
            return true;
        }
        if key.code == KeyCode::Tab {
            self.connection_focus = !self.connection_focus;
            return false;
        }
        if key.code == KeyCode::Char('[') {
            self.inspector_tab = self.inspector_tab.previous();
            return false;
        }
        if key.code == KeyCode::Char(']') {
            self.inspector_tab = self.inspector_tab.next();
            return false;
        }
        if key.code == KeyCode::Char('i') {
            self.screen = Screen::Inspector { scroll: 0 };
            return false;
        }
        if let KeyCode::Char(key @ ('m' | 'o')) = key.code {
            let kind = if key == 'm' {
                WorkspaceReferenceKind::Model
            } else {
                WorkspaceReferenceKind::Ontology
            };
            self.open_reference(kind, None);
            return false;
        }
        if self.connection_focus {
            self.tree_key(key);
            return false;
        }
        let identity = self.current_key();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.cursor = (self.cursor + 1).min(self.view().len().saturating_sub(1))
            }
            KeyCode::Char('/') => {
                self.screen = Screen::Search(self.filter.text.clone().unwrap_or_default())
            }
            KeyCode::Char('f') => {
                self.filter.status = match self.filter.status {
                    None => Some(MappingStatus::Suggested),
                    Some(MappingStatus::Suggested) => Some(MappingStatus::Confirmed),
                    Some(MappingStatus::Confirmed) => Some(MappingStatus::Ignore),
                    Some(MappingStatus::Ignore) => None,
                };
                self.cursor = 0;
                self.offset = 0;
            }
            KeyCode::Char('r') => self.start_browse(),
            KeyCode::Char(' ') => {
                if let (Some(w), Some(id)) = (&mut self.draft, identity) {
                    let selected = !w.selected().contains(&id);
                    if let Err(e) = w.select(id, selected) {
                        self.message = e.to_string()
                    }
                }
            }
            KeyCode::Char('*') => {
                let visible = self.view();
                if let Some(w) = &mut self.draft {
                    let keys = visible
                        .iter()
                        .filter_map(|i| SignalKey::of_row(&w.review().entries()[*i].row).ok())
                        .collect::<Vec<_>>();
                    if keys.is_empty() {
                        self.message = "No visible signals. c clears the selection.".into();
                        return false;
                    }
                    if keys.iter().all(|key| w.selected().contains(key)) {
                        for key in keys {
                            if let Err(e) = w.select(key, false) {
                                self.message = e.to_string();
                                return false;
                            }
                        }
                        self.message = format!(
                            "Visible selection cleared; {} hidden selections remain. c clears all.",
                            w.selected().len()
                        );
                        return false;
                    }
                    w.clear_selection();
                    for key in keys {
                        if let Err(e) = w.select(key, true) {
                            self.message = e.to_string();
                            return false;
                        }
                    }
                    self.message = format!(
                        "{} visible signals selected; hidden selection cleared. * toggles.",
                        w.selected().len()
                    );
                }
            }
            KeyCode::Char('c') => {
                if let Some(w) = &mut self.draft {
                    w.clear_selection();
                    self.message = "Selection cleared.".into();
                }
            }
            KeyCode::Char('g') => {
                if let (Some(w), Some(id)) = (&mut self.draft, identity) {
                    let asset = w
                        .review()
                        .entries()
                        .iter()
                        .find(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(&id))
                        .and_then(|e| AssetKey::of(&e.row, w.review().schema()));
                    if let Some(asset) = asset {
                        w.select_equipment(&id.device, &asset);
                        self.message = format!(
                            "{} rows selected for equipment {asset} on {} (includes hidden rows).",
                            w.selected().len(),
                            id.device
                        );
                    }
                }
            }
            KeyCode::Char('b') => {
                if self
                    .draft
                    .as_ref()
                    .is_some_and(|w| !w.selected().is_empty())
                {
                    self.screen = Screen::Bulk { action: 0 };
                } else {
                    self.message="Select rows first: Space toggles a row; * selects filtered rows; g selects this equipment.".into();
                }
            }
            KeyCode::Char('y' | 'n' | 'u') => {
                if let (Some(w), Some(id)) = (&mut self.draft, identity) {
                    let status = match key.code {
                        KeyCode::Char('y') => MappingStatus::Confirmed,
                        KeyCode::Char('n') => MappingStatus::Ignore,
                        _ => MappingStatus::Suggested,
                    };
                    match w.answer_row(&id, status) {
                        Ok(()) => self.dirty = true,
                        Err(e) => self.message = e.to_string(),
                    }
                }
            }
            KeyCode::Enter | KeyCode::Char('e') => {
                if let Some(id) = identity {
                    self.screen = Screen::Edit {
                        key: id,
                        field: 0,
                        value: String::new(),
                        editing: false,
                    }
                }
            }
            KeyCode::Char('t') => {
                if let Some(key) = identity {
                    match self.io.templates() {
                        Ok(names) => {
                            self.screen = Screen::Templates {
                                key,
                                names,
                                cursor: 0,
                            }
                        }
                        Err(e) => self.screen = Screen::Problem { text: e, scroll: 0 },
                    }
                }
            }
            KeyCode::Char('s') => {
                self.save();
            }
            KeyCode::Char('a') => {
                if let Some(w) = &self.draft {
                    match self.io.preview(w) {
                        Ok(text) => self.screen = Screen::Apply { text, scroll: 0 },
                        Err(e) => {
                            self.message = "Validation refused; draft edits retained.".into();
                            self.screen = Screen::Problem { text: e, scroll: 0 };
                        }
                    }
                }
            }
            _ => {}
        }
        false
    }
}

/// Presentation only: every outcome comes from the pure domain matcher.
pub fn template_text(proposal: &kyubi_context::mapping_template::TemplateProposal) -> String {
    use kyubi_context::mapping_template::TemplateOutcome;
    let mut text = format!(
        "Pattern {} -> {} on {}\nSource identities and place stay unchanged.\n",
        proposal.name, proposal.target, proposal.device
    );
    let mut count = 0;
    for matched in &proposal.matches {
        let detail = match &matched.outcome {
            TemplateOutcome::Match(k) => {
                count += 1;
                format!("Propose {}:{}", k.device, k.address)
            }
            TemplateOutcome::Missing => "MISSING: choose a source manually".into(),
            TemplateOutcome::Ambiguous(keys) => {
                format!("AMBIGUOUS: {} candidates; no change", keys.len())
            }
            TemplateOutcome::Reviewed(k) => {
                format!("Reviewed {}:{}; existing answer kept", k.device, k.address)
            }
            TemplateOutcome::Incompatible(keys) => format!(
                "INCOMPATIBLE type/units: {} candidates; no conversion inferred",
                keys.len()
            ),
        };
        text.push_str(&format!("{}: {detail}\n", matched.field.signal));
    }
    text.push_str(&format!("\ny accepts {count} compatible semantic proposals as Not sure.\nNo approvals or collection changes. Esc cancels."));
    text
}
