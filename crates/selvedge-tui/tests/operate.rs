//! Operate keyboard, responsive layout and full-cell-style snapshots.
#![allow(clippy::unwrap_used)]
#[path = "support/operate_fixture.rs"]
mod fixture;
#[path = "support/screen_snapshot.rs"]
mod screen_snapshot;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use selvedge_core::{TimestampMs, operations::StatusError};
use selvedge_tui::{operate::OperateApp, render::plain_text, theme::Theme};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn app(theme: Theme) -> OperateApp {
    let mut app = OperateApp::new(theme);
    for n in 1..=60 {
        let mut sample = fixture::snapshot();
        sample.at = TimestampMs::new(n * 1000);
        if n % 8 == 0 {
            sample.values_rate = None;
        }
        app.update(Ok(sample), TimestampMs::new(n * 1000));
    }
    app
}
fn render(app: &OperateApp, w: u16, h: u16, now: i64) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal
        .draw(|frame| app.render(frame, TimestampMs::new(now)))
        .unwrap();
    terminal.backend().buffer().clone()
}
fn check(name: &str, buffer: &Buffer) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    let actual = screen_snapshot::snapshot(buffer);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(path).unwrap());
}
#[test]
fn snapshots_include_colours_selection_overlays_and_fallbacks() {
    for (w, h) in [(80, 24), (160, 50)] {
        for screen in ["operate", "help", "inspector"] {
            let mut app = app(Theme::new(false, true));
            if screen == "help" {
                app.key(key(KeyCode::Char('?')));
            }
            if screen == "inspector" {
                app.key(key(KeyCode::Tab));
                app.key(key(KeyCode::Char('i')));
            }
            check(
                &format!("{screen}-operations-{w}x{h}.snap"),
                &render(&app, w, h, 60_000),
            );
        }
    }
    check(
        "operate-no-color-80x24.snap",
        &render(&app(Theme::new(true, true)), 80, 24, 60_000),
    );
    let buffer = render(&app(Theme::new(false, false)), 80, 24, 60_000);
    check("operate-ascii-80x24.snap", &buffer);
    assert!(plain_text(&buffer).is_ascii());
}
#[test]
fn style_and_error_evidence_do_not_depend_on_colour() {
    let mut app = app(Theme::new(false, true));
    let buffer = render(&app, 160, 50, 60_000);
    assert!(buffer.content.iter().any(|c| c.fg == Color::Red));
    assert!(buffer.content.iter().any(|c| c.fg == Color::Green));
    assert!(
        buffer
            .content
            .iter()
            .any(|c| c.modifier.contains(Modifier::REVERSED))
    );
    app.update(
        Err(StatusError::Unavailable("cannot read cache".into())),
        TimestampMs::new(60_001),
    );
    let text = plain_text(&render(&app, 80, 24, 60_001));
    assert!(text.contains("Unavailable"));
    assert!(text.contains("showing last sample"));
    for theme in [Theme::new(true, true), Theme::new(false, false)] {
        let buffer = render(&self::app(theme), 80, 24, 60_000);
        assert!(
            buffer
                .content
                .iter()
                .all(|c| c.fg == Color::Reset && c.bg == Color::Reset)
        );
        assert!(
            buffer
                .content
                .iter()
                .any(|c| c.modifier.contains(Modifier::BOLD))
        );
        assert!(
            buffer
                .content
                .iter()
                .any(|c| c.modifier.contains(Modifier::REVERSED))
        );
    }
}
#[test]
fn keys_staleness_missing_values_and_small_terminals() {
    let mut app = app(Theme::new(false, true));
    assert!(!app.key(key(KeyCode::Down)));
    app.key(key(KeyCode::Tab));
    app.key(key(KeyCode::Char('i')));
    assert!(plain_text(&render(&app, 80, 24, 60_000)).contains("ACKNOWLEDGED PREFIX"));
    app.key(key(KeyCode::Esc));
    app.key(key(KeyCode::Char('?')));
    assert!(plain_text(&render(&app, 80, 24, 60_000)).contains("Quit; collector keeps running"));
    app.key(key(KeyCode::Esc));
    assert!(plain_text(&render(&app, 80, 24, 70_000)).contains("Stale"));
    app.key(key(KeyCode::Down));
    app.key(key(KeyCode::Char('i')));
    let text = plain_text(&render(&app, 80, 24, 60_000));
    assert!(text.contains("unavailable"));
    assert!(plain_text(&render(&app, 30, 10, 60_000)).contains("Operate needs"));
    assert!(app.key(key(KeyCode::Char('q'))));
}
