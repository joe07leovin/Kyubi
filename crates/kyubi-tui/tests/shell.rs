//! Persistent tabs cannot discard Configure edits or bypass its quit guard.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_tui::{
    shell::{Shell, Tab},
    theme::Theme,
    workspace::Screen,
};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
#[test]
fn tabs_retain_edit_buffers_and_guard_global_quit() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.configure.screen = Screen::Search("pending text".into());
    shell.key(key(KeyCode::F(2)));
    assert_eq!(shell.tab, Tab::Operate);
    shell.key(key(KeyCode::F(1)));
    assert!(matches!(&shell.configure.screen,Screen::Search(s) if s=="pending text"));
    shell.key(key(KeyCode::F(2)));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(&shell.configure.screen,Screen::Search(s) if s=="pending text"));
    shell.configure.screen = Screen::Review;
    shell.key(key(KeyCode::F(2)));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(shell.configure.screen, Screen::Quit));
}
#[test]
fn inspect_search_accepts_q_without_bypassing_configure_guard() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.key(key(KeyCode::F(3)));
    shell.key(key(KeyCode::Char('/')));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert_eq!(shell.tab, Tab::Inspect);
    shell.key(key(KeyCode::Esc));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(shell.configure.screen, Screen::Quit));
}
#[test]
fn tab_bar_clears_the_underlying_header() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let line = kyubi_tui::render::plain_text(terminal.backend().buffer())
        .lines()
        .next()
        .unwrap()
        .to_owned();
    assert!(line.contains("F3 Inspect"));
    assert!(line.contains("F5 ▦ Model"));
    assert!(line.contains("F6 ◇ Ontology"));
    assert!(!line.contains("Metadata"));

    shell.configure.nerd_icons = true;
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let screen = kyubi_tui::render::plain_text(terminal.backend().buffer());
    let header = screen.lines().next().unwrap();
    assert!(header.contains("\u{f1b3} Model"));
    assert!(header.contains("\u{f0e8} Ontology"));

    shell.theme = Theme::new(true, false);
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let screen = kyubi_tui::render::plain_text(terminal.backend().buffer());
    let header = screen.lines().next().unwrap();
    assert!(header.is_ascii());
    assert!(header.contains("F6 Ontology"));
}

#[test]
fn model_class_link_returns_to_the_selected_equipment_and_preserves_configure() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.screen = Screen::Search("pending text".into());
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut screen = |shell: &mut Shell| {
        terminal
            .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
            .unwrap();
        kyubi_tui::render::plain_text(terminal.backend().buffer())
    };

    shell.key(key(KeyCode::F(5)));
    assert_eq!(shell.tab, Tab::Model);
    shell.key(key(KeyCode::Down));
    assert!(screen(&mut shell).contains("pressure | batch-plc | bar"));
    shell.key(key(KeyCode::Enter));
    assert_eq!(shell.tab, Tab::Ontology);
    assert!(screen(&mut shell).contains("Rules for vessel"));
    shell.key(key(KeyCode::F(2)));
    shell.key(key(KeyCode::F(6)));
    assert!(screen(&mut shell).contains("Esc back to equipment"));
    shell.key(key(KeyCode::Esc));
    assert_eq!(shell.tab, Tab::Model);
    assert!(screen(&mut shell).contains("pressure | batch-plc | bar"));
    shell.key(key(KeyCode::F(1)));
    assert!(matches!(&shell.configure.screen, Screen::Search(text) if text == "pending text"));
}
