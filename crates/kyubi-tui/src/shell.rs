//! One persistent application shell. Workspace switching never reconstructs Configure.
use crate::{
    operate::OperateApp,
    theme::{Settings, Theme, rgb},
    workspace::{ReferenceBrowser, Screen, WorkspaceApp},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use kyubi_adapter_contract::operations::{Snapshot, StatusError};
use kyubi_context::ports::WorkspaceIo;
use kyubi_core::{TimestampMs, WorkspaceReferenceKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;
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
    help: Option<crate::help::Help>,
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
        let theme = theme.with_settings(&settings);
        let mut configure = WorkspaceApp::new(io);
        configure.appearance_theme = theme;
        configure.no_color = theme.no_color;
        configure.utf8 = theme.utf8;
        Self {
            configure,
            operate: OperateApp::with_colors(theme, settings.colors).with_policy(settings.policy()),
            inspect: crate::inspect::InspectApp::new(theme.with_accent(settings.colors.writes))
                .with_policy(settings.inspection),
            business: crate::inspect::InspectApp::business_catalog_with_capacity(
                theme.with_accent(settings.colors.egress),
                settings.policy().business_catalog_capacity,
            )
            .with_policy(settings.inspection),
            model: None,
            ontology: None,
            ontology_linked: false,
            settings,
            help: None,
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
        if self.help.is_some() {
            return false;
        }
        self.tab == Tab::Configure && self.configure.mouse(event)
    }
    /// Switch with F1 through F6; Tab retains its existing in-workspace meaning.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        if let Some(help) = &mut self.help {
            if help.key(key, self.settings.inspection.query_max_bytes.get()) {
                self.help = None;
            }
            return false;
        }
        let help_allowed = match self.tab {
            Tab::Configure => match &self.configure.screen {
                Screen::Review => true,
                Screen::Setup(form) => !form.text_entry(),
                _ => false,
            },
            Tab::Inspect => !self.inspect.text_entry(),
            Tab::Business => !self.business.text_entry(),
            _ => true,
        };
        if key.code == KeyCode::Char('?') && help_allowed {
            self.help = Some(if let Screen::Setup(form) = &self.configure.screen {
                if self.tab == Tab::Configure {
                    crate::help::Help::from_rows(form.help_rows())
                } else {
                    crate::help::Help::new(
                        self.tab,
                        self.configure.connection_focus,
                        self.ontology_linked,
                    )
                }
            } else {
                crate::help::Help::new(
                    self.tab,
                    self.configure.connection_focus,
                    self.ontology_linked,
                )
            });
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
        let themes = [
            self.theme,
            self.configure.appearance_theme,
            self.operate.theme,
            self.inspect.theme,
            self.business.theme,
        ];
        if self.help.is_some() {
            self.theme = self.theme.without_focus();
            self.configure.appearance_theme = self.configure.appearance_theme.without_focus();
            self.operate.theme = self.operate.theme.without_focus();
            self.inspect.theme = self.inspect.theme.without_focus();
            self.business.theme = self.business.theme.without_focus();
        }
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
                        self.theme.with_accent(if self.tab == Tab::Model {
                            self.settings.colors.reads
                        } else {
                            self.settings.colors.ontology
                        }),
                        browser,
                        self.ontology_linked,
                    );
                }
            }
        }
        [
            self.theme,
            self.configure.appearance_theme,
            self.operate.theme,
            self.inspect.theme,
            self.business.theme,
        ] = themes;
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
        let icon = |tab| {
            if self.theme.utf8 && area.width >= 80 {
                match (tab, self.configure.nerd_icons) {
                    (Tab::Model, true) => "\u{f1b3} ",
                    (Tab::Ontology, true) => "\u{f0e8} ",
                    (Tab::Model, false) => "▦ ",
                    (Tab::Ontology, false) => "◇ ",
                    _ => "",
                }
            } else {
                ""
            }
        };
        let tabs_width = |compact: bool, keys_only: bool| {
            tabs.iter()
                .enumerate()
                .map(|(index, (tab, label, short, _))| {
                    format!(" F{} ", index + 1).width()
                        + if keys_only {
                            0
                        } else {
                            icon(*tab).width()
                                + if compact {
                                    short.width()
                                } else {
                                    label.width()
                                }
                        }
                })
                .sum::<usize>()
        };
        let full_width = self.settings.wordmark.width() + 2 + tabs_width(false, false);
        let full_status = self.operate.status_chip(now, false);
        let (status, status_style) = if full_width + full_status.0.width() < usize::from(area.width)
        {
            full_status
        } else {
            self.operate.status_chip(now, true)
        };
        let status_width = u16::try_from(status.width().saturating_add(1))
            .unwrap_or(u16::MAX)
            .min(area.width);
        let navigation_width = area.width.saturating_sub(status_width);
        let compact = full_width > usize::from(navigation_width);
        let keys_only =
            tabs_width(compact, false) > usize::from(navigation_width).saturating_sub(2);
        let captions_width = tabs_width(compact, keys_only);
        let show_logo = self.theme.utf8
            && area.width >= self.settings.logo_min_width
            && !self.settings.logo.is_empty()
            && self.settings.logo.width() + 1 + self.settings.wordmark.width() + 2 + captions_width
                <= usize::from(navigation_width);
        let logo_width = if show_logo {
            self.settings.logo.width() + 1
        } else {
            0
        };
        let wordmark = self.theme.fit(
            &self.settings.wordmark,
            usize::from(navigation_width).saturating_sub(captions_width + logo_width + 2),
        );
        let chrome = if self.theme.no_color {
            self.theme.bar()
        } else {
            Style::default()
                .bg(rgb(self.settings.header_background))
                .fg(rgb(self.settings.header_foreground))
        };
        let mut spans = Vec::new();
        if show_logo {
            let logo = if self.theme.no_color {
                self.theme.heading()
            } else {
                self.theme.heading().fg(rgb(self.settings.logo_color))
            };
            spans.push(Span::styled(format!(" {}", self.settings.logo), logo));
        }
        spans.push(Span::styled(
            format!(" {wordmark} "),
            self.theme.heading().patch(self.theme.accent()),
        ));
        for (index, (tab, label, short, color)) in tabs.into_iter().enumerate() {
            let label = if keys_only {
                ""
            } else if compact {
                short
            } else {
                label
            };
            let icon = if keys_only { "" } else { icon(tab) };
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
        if self.tab != Tab::Configure
            && Line::from(spans.clone()).width() + " Read only".width()
                <= usize::from(navigation_width)
        {
            spans.push(Span::styled(" Read only", self.theme.dim()));
        }
        frame.render_widget(
            ratatui::widgets::Clear,
            Rect::new(area.x, area.y, area.width, area.height.min(1)),
        );
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(chrome),
            Rect::new(area.x, area.y, navigation_width, area.height.min(1)),
        );
        if status_width > 0 {
            frame.render_widget(
                Paragraph::new(status)
                    .style(chrome.patch(status_style))
                    .alignment(ratatui::layout::Alignment::Right),
                Rect::new(
                    area.right() - status_width,
                    area.y,
                    status_width,
                    area.height.min(1),
                ),
            );
        }

        if self.tab != Tab::Configure || matches!(self.configure.screen, Screen::Review) {
            let hint = crate::help::hint(
                self.tab,
                self.configure.connection_focus,
                self.ontology_linked,
                area.width as usize,
                self.theme.utf8,
            );
            let rect = Rect::new(
                area.x,
                area.bottom().saturating_sub(1),
                area.width,
                area.height.min(1),
            );
            frame.render_widget(ratatui::widgets::Clear, rect);
            frame.render_widget(
                Paragraph::new(self.theme.fit(&hint, area.width as usize))
                    .style(self.theme.dim())
                    .alignment(ratatui::layout::Alignment::Right),
                rect,
            );
        }
        if let Some(help) = &self.help {
            help.render(frame, self.theme);
        }
    }
}
