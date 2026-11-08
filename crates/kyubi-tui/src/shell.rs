//! One persistent application shell. Workspace switching never reconstructs Configure.
use crate::{
    operate::OperateApp,
    theme::{Settings, Theme, rgb},
    workspace::{ReferenceBrowser, Screen, WorkspaceApp},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use kyubi_core::{
    TimestampMs,
    operations::{Snapshot, StatusError},
    ports::{WorkspaceIo, WorkspaceReferenceKind},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
/// Primary read/write-review versus read-only workspaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Existing reviewed configuration workflow.
    Configure,
    /// Operational observations.
    Operate,
    /// Immutable evidence browser.
    Inspect,
    /// Business revisions and their record context.
    Business,
    /// Applied plant mapping.
    Model,
    /// Configured classes, measures, and inherited rules.
    Ontology,
}
/// Persistent workspace controllers owned by one terminal session.
pub struct Shell {
    /// Configure controller, including unsaved buffers and cancellable discovery.
    pub configure: WorkspaceApp,
    /// Read-only operational controller.
    pub operate: OperateApp,
    /// Bounded immutable evidence controller.
    pub inspect: crate::inspect::InspectApp,
    /// Independent business evidence browser.
    pub business: crate::inspect::InspectApp,
    model: Option<ReferenceBrowser>,
    ontology: Option<ReferenceBrowser>,
    ontology_linked: bool,
    settings: Settings,
    /// Currently visible workspace.
    pub tab: Tab,
    /// Shared terminal theme.
    pub theme: Theme,
}
impl Shell {
    /// Construct once; tab changes preserve every controller.
    pub fn new(io: Box<dyn WorkspaceIo>, theme: Theme) -> Self {
        Self::with_settings(io, theme, Settings::default())
    }

    /// Construct the shell with deployment-specific presentation settings.
    pub fn with_settings(io: Box<dyn WorkspaceIo>, theme: Theme, settings: Settings) -> Self {
        let mut configure = WorkspaceApp::new(io);
        configure.no_color = theme.no_color;
        configure.utf8 = theme.utf8;
        Self {
            configure,
            operate: OperateApp::with_colors(theme, settings.colors).with_policy(settings.policy()),
            inspect: crate::inspect::InspectApp::new(theme).with_policy(settings.inspection),
            business: crate::inspect::InspectApp::business_catalog_with_capacity(
                theme,
                settings.policy().business_catalog_capacity,
            )
            .with_policy(settings.inspection),
            model: None,
            ontology: None,
            ontology_linked: false,
            settings,
            tab: Tab::Configure,
            theme,
        }
    }
    /// Poll discovery even when its workspace is hidden.
    pub fn tick(&mut self) -> bool {
        let mut changed = self.configure.poll_storage();
        changed |= self.configure.poll_connection_preview();
        changed |= self.configure.poll_business_preview();
        if self.configure.busy {
            self.configure.tick();
            changed = true;
        }
        changed
    }
    /// Accept the same bounded read-only status contract as the CLI.
    pub fn status(&mut self, result: Result<Snapshot, StatusError>, now: TimestampMs) {
        self.operate.update(result, now);
    }
    fn show_reference(&mut self, tab: Tab) {
        let (slot, kind) = if tab == Tab::Model {
            (&mut self.model, WorkspaceReferenceKind::Model)
        } else {
            (&mut self.ontology, WorkspaceReferenceKind::Ontology)
        };
        if slot.is_none() {
            *slot = Some(self.configure.reference(kind, None));
        }
        self.tab = tab;
    }

    fn reference_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Esc => {
                self.tab = if self.tab == Tab::Ontology && self.ontology_linked {
                    self.ontology_linked = false;
                    Tab::Model
                } else {
                    Tab::Configure
                };
            }
            KeyCode::Char('m') => self.show_reference(Tab::Model),
            KeyCode::Char('o') => self.show_reference(Tab::Ontology),
            KeyCode::Enter if self.tab == Tab::Model => {
                if let Some(class) = self
                    .model
                    .as_ref()
                    .and_then(ReferenceBrowser::selected_class)
                {
                    self.ontology = Some(
                        self.configure
                            .reference(WorkspaceReferenceKind::Ontology, Some(class)),
                    );
                    self.ontology_linked = true;
                    self.tab = Tab::Ontology;
                }
            }
            KeyCode::Char('r') => {
                if self.tab == Tab::Model {
                    self.model = None;
                } else {
                    self.ontology = None;
                }
                self.show_reference(self.tab);
            }
            _ => {
                let browser = if self.tab == Tab::Model {
                    &mut self.model
                } else {
                    &mut self.ontology
                };
                if let Some(browser) = browser {
                    browser.navigate(code);
                }
            }
        }
    }

    /// Mouse support is currently scoped to Configure connection setup.
    pub fn mouse(&mut self, event: crossterm::event::MouseEvent) -> bool {
        self.tab == Tab::Configure && self.configure.mouse(event)
    }
    /// Switch with F1 through F6; Tab retains its existing in-workspace meaning.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        match key.code {
            KeyCode::F(1) => {
                self.tab = Tab::Configure;
                return false;
            }
            KeyCode::F(2) => {
                self.tab = Tab::Operate;
                return false;
            }
            KeyCode::F(3) => {
                self.tab = Tab::Inspect;
                return false;
            }
            KeyCode::F(4) => {
                self.tab = Tab::Business;
                return false;
            }
            KeyCode::F(5) => {
                self.show_reference(Tab::Model);
                return false;
            }
            KeyCode::F(6) => {
                self.show_reference(Tab::Ontology);
                return false;
            }
            _ => {}
        }
        if self.tab != Tab::Configure
            && ((key.code == KeyCode::Char('q')
                && !((self.tab == Tab::Inspect && self.inspect.text_entry())
                    || (self.tab == Tab::Business && self.business.text_entry())))
                || (key.code == KeyCode::Char('c')
                    && key.modifiers.contains(KeyModifiers::CONTROL)))
        {
            self.tab = Tab::Configure;
            if !matches!(self.configure.screen, Screen::Review) || self.configure.help {
                self.configure.message =
                    "Finish or cancel the Configure dialog before exiting; edits retained.".into();
                return false;
            }
            return self
                .configure
                .key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        }
        match self.tab {
            Tab::Configure
                if !self.configure.help
                    && matches!(self.configure.screen, Screen::Review)
                    && matches!(key.code, KeyCode::Char('m' | 'o')) =>
            {
                self.show_reference(if key.code == KeyCode::Char('m') {
                    Tab::Model
                } else {
                    Tab::Ontology
                });
                false
            }
            Tab::Configure => self.configure.key(key),
            Tab::Operate => self.operate.key(key),
            Tab::Business => {
                self.business.key(key);
                false
            }
            Tab::Inspect => {
                self.inspect.key(key);
                false
            }
            Tab::Model | Tab::Ontology => {
                self.reference_key(key.code);
                false
            }
        }
    }
    /// Draw one controller and a shared tab bar; the existing panel layouts remain intact.
    pub fn render(&mut self, frame: &mut Frame, now: TimestampMs) {
        match self.tab {
            Tab::Configure => self.configure.render(frame),
            Tab::Operate => self.operate.render(frame, now),
            Tab::Inspect => self.inspect.render(frame),
            Tab::Business => self.business.render(frame),
            Tab::Model | Tab::Ontology => {
                let browser = if self.tab == Tab::Model {
                    &self.model
                } else {
                    &self.ontology
                };
                if let Some(browser) = browser {
                    crate::workspace_render::render_reference(
                        frame,
                        frame.area(),
                        self.theme,
                        browser,
                        self.ontology_linked,
                    );
                }
            }
        }
        let area = frame.area();
        let colors = self.settings.colors;
        let tabs = [
            (Tab::Configure, "Configure", "Cfg", rgb(colors.configure)),
            (Tab::Operate, "Operate", "Ops", rgb(colors.ingress)),
            (Tab::Inspect, "Inspect", "Log", rgb(colors.writes)),
            (Tab::Business, "Business", "Biz", rgb(colors.egress)),
            (Tab::Model, "Model", "Model", rgb(colors.reads)),
            (Tab::Ontology, "Ontology", "Ont", rgb(colors.ontology)),
        ];
        let chrome = if self.theme.no_color {
            self.theme.bar()
        } else {
            Style::default()
                .bg(rgb(self.settings.header_background))
                .fg(rgb(self.settings.header_foreground))
        };
        let mut spans = Vec::new();
        let show_logo = self.theme.utf8
            && area.width >= self.settings.logo_min_width
            && !self.settings.logo.is_empty();
        if show_logo {
            let logo = if self.theme.no_color {
                self.theme.heading()
            } else {
                self.theme.heading().fg(rgb(self.settings.logo_color))
            };
            spans.push(Span::styled(format!(" {}", self.settings.logo), logo));
        }
        spans.push(Span::styled(
            format!(" {} ", self.settings.wordmark),
            self.theme.heading().patch(self.theme.accent()),
        ));
        for (index, (tab, label, short, color)) in tabs.into_iter().enumerate() {
            let compact = area.width < 78
                || (show_logo && area.width < 96 && matches!(tab, Tab::Configure | Tab::Business));
            let label = if compact { short } else { label };
            let icon = if self.theme.utf8 && area.width >= 80 {
                match (tab, self.configure.nerd_icons) {
                    (Tab::Model, true) => "\u{f1b3} ",
                    (Tab::Ontology, true) => "\u{f0e8} ",
                    (Tab::Model, false) => "▦ ",
                    (Tab::Ontology, false) => "◇ ",
                    _ => "",
                }
            } else {
                ""
            };
            let key_style = if self.theme.no_color {
                Style::default()
            } else {
                Style::default().fg(color)
            };
            let selection = if tab == self.tab {
                self.theme.selection()
            } else {
                Style::default()
            };
            spans.push(Span::styled(
                format!(" F{} ", index + 1),
                selection.patch(key_style),
            ));
            spans.push(Span::styled(format!("{icon}{label}"), selection));
        }
        if self.tab != Tab::Configure && area.width >= 92 {
            spans.push(Span::styled(" Read only", self.theme.dim()));
        }
        frame.render_widget(
            ratatui::widgets::Clear,
            Rect::new(area.x, area.y, area.width, area.height.min(1)),
        );
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(chrome),
            Rect::new(area.x, area.y, area.width, area.height.min(1)),
        );
    }
}
