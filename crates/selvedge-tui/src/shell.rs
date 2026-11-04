//! One persistent application shell. Workspace switching never reconstructs Configure.
use crate::{
    operate::OperateApp,
    theme::Theme,
    workspace::{Screen, WorkspaceApp},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
};
use selvedge_core::{
    TimestampMs,
    operations::{Snapshot, StatusError},
    ports::WorkspaceIo,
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
    /// Currently visible workspace.
    pub tab: Tab,
    /// Shared terminal theme.
    pub theme: Theme,
}
impl Shell {
    /// Construct once; tab changes preserve every controller.
    pub fn new(io: Box<dyn WorkspaceIo>, theme: Theme) -> Self {
        let mut configure = WorkspaceApp::new(io);
        configure.no_color = theme.no_color;
        configure.utf8 = theme.utf8;
        Self {
            configure,
            operate: OperateApp::new(theme),
            inspect: crate::inspect::InspectApp::new(theme),
            business: crate::inspect::InspectApp::business(theme),
            tab: Tab::Configure,
            theme,
        }
    }
    /// Poll discovery even when its workspace is hidden.
    pub fn tick(&mut self) {
        if self.configure.busy {
            self.configure.tick();
        }
    }
    /// Accept the same bounded read-only status contract as the CLI.
    pub fn status(&mut self, result: Result<Snapshot, StatusError>, now: TimestampMs) {
        self.operate.update(result, now);
    }
    /// Switch with F1 through F4; Tab retains its existing in-workspace meaning.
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
        }
    }
    /// Draw one controller and a shared tab bar; the existing panel layouts remain intact.
    pub fn render(&mut self, frame: &mut Frame, now: TimestampMs) {
        match self.tab {
            Tab::Configure => self.configure.render(frame),
            Tab::Operate => self.operate.render(frame, now),
            Tab::Inspect => self.inspect.render(frame),
            Tab::Business => self.business.render(frame),
        }
        let area = frame.area();
        let tabs = [
            (Tab::Configure, " F1 Configure "),
            (Tab::Operate, " F2 Operate "),
            (Tab::Inspect, " F3 Inspect "),
            (Tab::Business, " F4 Business "),
        ];
        let mut spans = vec![Span::styled(" Selvedge ", self.theme.heading())];
        for (tab, label) in tabs {
            spans.push(Span::styled(
                label,
                if tab == self.tab {
                    self.theme.selection()
                } else {
                    self.theme.dim()
                },
            ));
        }
        if self.tab != Tab::Configure {
            spans.push(Span::styled(" Read only", self.theme.dim()));
        }
        frame.render_widget(
            ratatui::widgets::Clear,
            Rect::new(area.x, area.y, area.width, area.height.min(1)),
        );
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(self.theme.bar()),
            Rect::new(area.x, area.y, area.width, area.height.min(1)),
        );
    }
}
