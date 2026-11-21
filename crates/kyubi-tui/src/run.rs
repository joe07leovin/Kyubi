//! Terminal initialisation, panic hook, and the event loop.

use std::io::{self, Stdout};
use std::path::PathBuf;
use std::time::SystemTime;

use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::ports::DraftSave;
use kyubi_context_contract::context_audit::MappingApply;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::app::{Action, App, DraftContext};

struct NoApply;
impl MappingApply for NoApply {
    fn apply(
        &self,
        _draft: &[u8],
        _open_digest: &str,
        _change: kyubi_context_contract::context_audit::MappingChange,
    ) -> Result<usize, kyubi_context_contract::context_audit::MappingApplyError> {
        Err(
            kyubi_context_contract::context_audit::MappingApplyError::Other(
                "no mapping store configured (run `mapping review` from the CLI)".to_owned(),
            ),
        )
    }
}

struct NoSave;
impl DraftSave for NoSave {
    fn serialize(
        &self,
        _session: &ReviewSession,
    ) -> Result<kyubi_context::mapping_review::SerializedReview, String> {
        Err("no draft file configured (run `mapping review` from the CLI)".to_owned())
    }
}

/// Runs the TUI with in-memory rows only (the example mode, no draft file).
pub fn run(session: ReviewSession) -> io::Result<()> {
    run_with_context(
        session,
        "none".to_owned(),
        (None, 0),
        PathBuf::from("draft.csv"),
        None,
        Box::new(NoApply),
        Box::new(NoSave),
    )
}

/// Runs the TUI with a draft file, an open-time digest, and write-back ports.
///
/// `draft_meta` is `(mtime, size)` at open time. `by` is the reviewer's name (for history).
#[allow(clippy::too_many_arguments)]
pub fn run_with_context(
    session: ReviewSession,
    open_digest: String,
    draft_meta: (Option<SystemTime>, u64),
    draft_path: PathBuf,
    by: Option<String>,
    applier: Box<dyn MappingApply>,
    saver: Box<dyn DraftSave>,
) -> io::Result<()> {
    install_panic_hook();
    let mut terminal = init_terminal()?;
    let ctx = DraftContext {
        open_digest,
        draft_meta,
        draft_path,
        by,
        applier,
        saver,
    };
    let result = event_loop(&mut terminal, session, ctx);
    restore_terminal(&mut terminal)?;
    result
}

fn init_terminal() -> io::Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    let result = (|| {
        execute!(stdout, EnterAlternateScreen)?;
        Terminal::new(CrosstermBackend::new(stdout)).map_err(io::Error::other)
    })();
    if result.is_err() {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
    result
}

fn mouse_capture(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    enabled: bool,
) -> io::Result<()> {
    if enabled {
        execute!(terminal.backend_mut(), EnableMouseCapture)
    } else {
        execute!(terminal.backend_mut(), DisableMouseCapture)
    }
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> io::Result<()> {
    let raw = disable_raw_mode();
    let screen = execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen,
        crossterm::cursor::Show,
    );
    raw.and(screen)?;
    terminal.show_cursor().map_err(io::Error::other)
}

fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            DisableMouseCapture,
            LeaveAlternateScreen,
            crossterm::cursor::Show,
        );
        original(info);
    }));
}

/// Prompts for workspace and WAL paths and a collector ID. Enter submits
/// the form to the application, which owns filesystem validation and writes.
pub fn setup_workspace<T>(
    mut create: impl FnMut(&[String; 3]) -> Result<T, String>,
) -> io::Result<Option<T>> {
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    use ratatui::text::{Line, Text};
    use ratatui::widgets::{Paragraph, Wrap};

    let mut terminal = init_terminal()?;
    let result = (|| {
        let labels = [
            "Workspace directory",
            "Existing empty WAL directory",
            "Collector ID",
        ];
        let mut fields: [String; 3] = Default::default();
        let mut selected = 0;
        let mut error: Option<String> = None;
        loop {
            terminal.draw(|frame| {
                let mut lines = vec![
                    Line::from("Kyubi · Create workspace"),
                    Line::from("Enter absolute paths. Confirm the WAL volume is mounted."),
                    Line::from(""),
                ];
                lines.extend(labels.iter().zip(&fields).enumerate().map(
                    |(index, (label, value))| {
                        let marker = if index == selected { ">" } else { " " };
                        Line::from(format!("{marker} {label}: {value}"))
                    },
                ));
                lines.push(Line::from(""));
                lines.push(Line::from(
                    "Tab / Shift+Tab  Move   Enter  Create   Esc  Cancel",
                ));
                if let Some(message) = &error {
                    lines.extend(Text::from(message.as_str()).lines);
                }
                frame.render_widget(
                    Paragraph::new(lines).wrap(Wrap { trim: false }),
                    frame.area(),
                );
            })?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            match key.code {
                KeyCode::Esc => return Ok(None),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Ok(None);
                }
                KeyCode::Tab | KeyCode::Down => selected = (selected + 1) % fields.len(),
                KeyCode::BackTab | KeyCode::Up => {
                    selected = (selected + fields.len() - 1) % fields.len();
                }
                KeyCode::Backspace => {
                    fields[selected].pop();
                }
                KeyCode::Enter => match create(&fields) {
                    Ok(workspace) => return Ok(Some(workspace)),
                    Err(message) => error = Some(message),
                },
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    fields[selected].push(c);
                }
                _ => {}
            }
        }
    })();
    restore_terminal(&mut terminal)?;
    result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    session: ReviewSession,
    ctx: DraftContext,
) -> io::Result<()> {
    let mut app = App::new_with_context(session, ctx);
    loop {
        terminal.draw(|f| app.render(f)).map_err(io::Error::other)?;
        if let Event::Key(key) = event::read()?
            && let Some(Action::Quit) = app.handle_key(key)
        {
            break;
        }
    }
    Ok(())
}

/// Connection-first event loop. Polling a worker completion is nonblocking;
/// terminal events wake every 100ms so Esc remains responsive during discovery.
pub fn run_workspace(io: Box<dyn kyubi_context::ports::WorkspaceIo>) -> io::Result<()> {
    let policy = crate::theme::default_ui_policy();
    let mut app = crate::workspace::WorkspaceApp::new(io);
    install_panic_hook();
    let mut terminal = init_terminal()?;
    let result = (|| -> io::Result<()> {
        let mut redraw = true;
        let mut captured = false;
        loop {
            let wanted = !app.help
                && matches!(
                    app.screen,
                    crate::workspace::Screen::Review | crate::workspace::Screen::Setup(_)
                );
            if wanted != captured {
                mouse_capture(&mut terminal, wanted)?;
                captured = wanted;
            }
            redraw |= app.poll_storage();
            redraw |= app.poll_connection_preview();
            redraw |= app.poll_business_preview();
            if app.busy || redraw {
                let was_busy = app.busy;
                app.tick();
                redraw |= was_busy && !app.busy;
            }
            if redraw {
                terminal.draw(|frame| app.render(frame))?;
                redraw = false;
            }
            if event::poll(std::time::Duration::from_millis(policy.event_poll_ms.get()))? {
                match event::read()? {
                    Event::Key(key) if key.kind != crossterm::event::KeyEventKind::Release => {
                        if app.key(key) {
                            break;
                        }
                        redraw = true;
                    }
                    Event::Mouse(event) => {
                        if app.mouse(event) {
                            break;
                        }
                        redraw = true;
                    }
                    Event::Resize(_, _) => redraw = true,
                    _ => {}
                }
            }
        }
        Ok(())
    })();
    restore_terminal(&mut terminal)?;
    result
}

/// Read-only operations event loop. A bounded background reader cannot block terminal input.
pub fn run_application(
    io: Box<dyn kyubi_context::ports::WorkspaceIo>,
    mut evidence: Box<dyn kyubi_adapter_contract::inspect::EvidenceRead>,
    mut business_evidence: Box<dyn kyubi_adapter_contract::inspect::EvidenceRead>,
    reader: Box<dyn kyubi_adapter_contract::operations::StatusRead>,
    theme: crate::theme::Theme,
    settings: crate::theme::Settings,
) -> io::Result<()> {
    use crate::shell::Tab;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use std::time::{Duration, Instant};
    let policy = settings.policy();
    let mut app = crate::shell::Shell::with_settings(io, theme, settings);
    install_panic_hook();
    let mut terminal = init_terminal()?;
    let stop = Arc::new(AtomicBool::new(false));
    let halt = stop.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let result = (|| -> io::Result<()> {
        std::thread::Builder::new()
            .name("kyubi-operate-reader".into())
            .spawn(move || {
                while !halt.load(Ordering::Acquire) {
                    if let Err(mpsc::TrySendError::Disconnected(_)) = tx.try_send(reader.snapshot())
                    {
                        break;
                    }
                    // No join on quit: a stalled filesystem/status adapter must not trap the terminal.
                    std::thread::sleep(Duration::from_millis(policy.head_poll_ms.get()));
                }
            })?;
        let (requests, work) = mpsc::sync_channel::<(Tab, (u64, crate::inspect::Job))>(1);
        let (results, replies) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("kyubi-inspect-reader".into())
            .spawn(move || {
                while let Ok((tab, (generation, job))) = work.recv() {
                    let evidence = if tab == Tab::Business {
                        &mut business_evidence
                    } else {
                        &mut evidence
                    };
                    let reply = match job {
                        crate::inspect::Job::Page(request) => {
                            evidence.page(&request).map(crate::inspect::Reply::Page)
                        }
                        crate::inspect::Job::Head(kind) => {
                            evidence.head(kind).map(crate::inspect::Reply::Head)
                        }
                    };
                    if results.send((generation, reply)).is_err() {
                        break;
                    }
                }
            })?;
        let mut evidence_tab = None;
        let mut head_tick = Instant::now();
        let mut redraw = true;
        let mut last = Instant::now();
        let mut captured = false;
        loop {
            let wanted = app.tab == Tab::Configure
                && !app.configure.help
                && matches!(
                    app.configure.screen,
                    crate::workspace::Screen::Review | crate::workspace::Screen::Setup(_)
                );
            if wanted != captured {
                mouse_capture(&mut terminal, wanted)?;
                captured = wanted;
            }
            let now = || {
                kyubi_core::TimestampMs::new(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
                )
            };
            if let Ok((generation, reply)) = replies.try_recv() {
                match evidence_tab.take() {
                    Some(Tab::Inspect) => app.inspect.receive(generation, reply),
                    Some(Tab::Business) => app.business.receive(generation, reply),
                    _ => {}
                }
                redraw = true;
            }
            let browser = match app.tab {
                Tab::Inspect => Some(&mut app.inspect),
                Tab::Business => Some(&mut app.business),
                _ => None,
            };
            if let Some(browser) = browser {
                if head_tick.elapsed() >= Duration::from_millis(policy.head_poll_ms.get()) {
                    browser.poll_head();
                    head_tick = Instant::now();
                }
                if evidence_tab.is_none()
                    && let Some(work) = browser.take_work()
                {
                    if requests.try_send((app.tab, work)).is_err() {
                        return Err(io::Error::other("evidence reader stopped"));
                    }
                    evidence_tab = Some(app.tab);
                    redraw = true;
                }
            }
            if let Ok(sample) = rx.try_recv() {
                app.status(sample, now());
                redraw = true;
            }
            if last.elapsed() >= Duration::from_millis(policy.redraw_ms.get()) {
                redraw = true;
                last = Instant::now();
            }
            redraw |= app.tick();
            if redraw {
                terminal.draw(|frame| app.render(frame, now()))?;
                redraw = false;
            }
            if event::poll(Duration::from_millis(policy.event_poll_ms.get()))? {
                match event::read()? {
                    Event::Key(key) => {
                        if app.key(key) {
                            break;
                        }
                        redraw = true;
                    }
                    Event::Mouse(event) => {
                        if app.mouse(event) {
                            break;
                        }
                        redraw = true;
                    }
                    Event::Resize(_, _) => redraw = true,
                    _ => {}
                }
            }
        }
        Ok(())
    })();
    stop.store(true, Ordering::Release);
    restore_terminal(&mut terminal)?;
    result
}
