//! Deterministic read-only screen preview: cargo run -p kyubi-tui --example operate -- --dump
#[path = "../tests/support/operate_fixture.rs"]
mod fixture;
use kyubi_core::TimestampMs;
use kyubi_tui::{operate::OperateApp, render::plain_text, theme::Theme};
fn main() -> std::io::Result<()> {
    let mut app = OperateApp::new(Theme::new(std::env::var_os("NO_COLOR").is_some(), true));
    app.update(Ok(fixture::snapshot()), TimestampMs::new(60_000));
    for (w, h) in [(80, 24), (160, 50)] {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h))
            .unwrap_or_else(|never| match never {});
        terminal
            .draw(|frame| app.render(frame, TimestampMs::new(60_000)))
            .unwrap_or_else(|never| match never {});
        println!("{w}x{h}\n{}", plain_text(terminal.backend().buffer()));
    }
    Ok(())
}
