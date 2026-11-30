//! Operate keyboard, responsive layout and full-cell-style snapshots.
#![allow(clippy::unwrap_used)]
#[path = "support/operate_fixture.rs"]
mod fixture;
#[path = "support/screen_snapshot.rs"]
mod screen_snapshot;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_adapter_contract::operations::StatusError;
use kyubi_core::TimestampMs;
use kyubi_tui::{operate::OperateApp, render::plain_text, theme::Theme};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn storage_gauges_use_measured_denominators_and_independent_sample_age() {
    let mut app = OperateApp::new(Theme::new(false, true));
    let mut sample = fixture::snapshot();
    sample.at = TimestampMs::new(60_000);
    sample.storage = Some(kyubi_adapter_contract::operations::StorageObservation {
        at_ms: 60_000,
        wal_segment_bytes: Some(20),
        total_bytes: Some(100),
        free_bytes: Some(38),
        available_bytes: Some(30),
        unavailable: None,
        intake_paused_since_ms: None,
        reserve_bytes: None,
        set_aside_values: None,
    });
    app.update(Ok(sample.clone()), sample.at);
    let text = plain_text(&render(&app, 160, 50, 60_000));
    assert!(text.contains("62.0%"));
    assert!(text.contains("20 / 100 bytes"));
    assert!(text.contains("Caller available: 30 bytes"));
    sample.at = TimestampMs::new(120_000);
    app.update(Ok(sample), TimestampMs::new(120_000));
    let text = plain_text(&render(&app, 160, 50, 120_000));
    assert!(text.contains("no fresh measurement"));
    assert!(!text.contains("62.0%"));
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
fn dashboard_explains_the_trend_and_separates_sources_from_publishers() {
    let theme = Theme::new(false, true);
    let app = app(theme);
    let compact = plain_text(&render(&app, 80, 24, 60_000));
    assert!(compact.contains("Ingress"));
    assert!(compact.contains("Egress"));
    assert!(compact.contains("WAL writes"));
    assert!(compact.contains("Reads"));
    assert!(compact.contains("Not measured"));
    assert!(compact.contains("Sealed readings/s"));
    assert!(compact.contains("peak"));
    assert!(compact.contains("newest right"));
    assert!(compact.contains("Selected connection"));
    let wide = plain_text(&render(&app, 160, 50, 60_000));
    assert!(wide.contains("Sources"));
    assert!(wide.contains("Kyubi Host / publishers"));

    let mut first = OperateApp::new(theme);
    let sample = fixture::snapshot();
    let now = sample.at;
    first.update(Ok(sample), now);
    let text = plain_text(&render(&first, 80, 24, now.get()));
    assert!(text.contains("Waiting for samples"));
    assert!(!text.contains("peak"));
}
#[test]
fn style_and_error_evidence_do_not_depend_on_colour() {
    let mut app = app(Theme::new(false, true));
    let buffer = render(&app, 160, 50, 60_000);
    assert!(
        buffer
            .content
            .iter()
            .any(|c| Some(c.fg) == Theme::new(false, true).failure().fg)
    );
    assert!(
        buffer
            .content
            .iter()
            .any(|c| Some(c.fg) == Theme::new(false, true).success().fg)
    );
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
