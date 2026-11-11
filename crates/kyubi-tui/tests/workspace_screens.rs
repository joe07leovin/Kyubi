//! Snapshots include every cell style, not just terminal text.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use kyubi_tui::workspace::Screen;
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};

#[test]
fn model_opens_the_selected_equipment_class_at_both_sizes() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use kyubi_tui::render::plain_text;

    for (width, height) in [(80, 24), (160, 50)] {
        let (mut app, _) = fake::app();
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        app.key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        terminal.draw(|frame| app.render(frame)).unwrap();
        let screen = plain_text(terminal.backend().buffer());
        assert!(screen.contains("Plant model"));
        assert!(screen.contains("level | batch-plc | m"));

        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        terminal.draw(|frame| app.render(frame)).unwrap();
        let screen = plain_text(terminal.backend().buffer());
        assert!(screen.contains("Ontology"));
        assert!(screen.contains("Rules for tank"));
        assert!(!screen.contains("Rules for vessel"));

        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.screen, Screen::Review));
    }
}

#[test]
fn configure_explains_how_to_browse_and_shows_pending_discovery() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use kyubi_tui::{render::plain_text, workspace::WorkspaceApp};
    use std::sync::{Arc, Mutex};

    let state = Arc::new(Mutex::new(fake::State::default()));
    let mut app = WorkspaceApp::new(Box::new(fake::Fake {
        state: state.clone(),
        initial: None,
    }));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut render = |app: &mut WorkspaceApp| {
        terminal.draw(|frame| app.render(frame)).unwrap();
        plain_text(terminal.backend().buffer())
    };

    assert!(render(&mut app).contains("Browse a connection"));
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(render(&mut app).contains("Loading signals"));
    state.lock().unwrap().queued = Some(Err("Test browse failed".into()));
    app.tick();
    let screen = render(&mut app);
    assert!(screen.contains("Test browse failed"));
    assert!(!screen.contains("Loading signals"));
}

fn snapshot(buffer: &Buffer) -> String {
    let mut out = format!(
        "TEXT {}x{}\n{}STYLES (inclusive column ranges: foreground/background/modifiers)\n",
        buffer.area.width,
        buffer.area.height,
        kyubi_tui::render::plain_text(buffer)
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    );
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            let cell = buffer.cell((x, y)).unwrap();
            let style = (cell.fg, cell.bg, cell.modifier);
            let start = x;
            while x + 1 < buffer.area.width {
                let c = buffer.cell((x + 1, y)).unwrap();
                if (c.fg, c.bg, c.modifier) != style {
                    break;
                }
                x += 1;
            }
            out.push_str(&format!(
                "{y:02}:{start:03}-{x:03} {:?}/{:?}/{:?}\n",
                style.0, style.1, style.2
            ));
            x += 1;
        }
    }
    out
}
#[test]
fn committed_workspace_screens_and_monochrome_styles() {
    for (width, height) in [(80, 24), (160, 50)] {
        for name in [
            "source-tab",
            "review-tab",
            "nerd-icons",
            "ascii",
            "inspector",
            "tree",
            "connections",
            "templates",
            "capture-template",
            "template-preview",
            "problem",
            "review",
            "bulk-fields",
            "bulk-fields-preview",
            "bulk",
            "bulk-confirm",
            "apply",
            "help",
            "search",
            "edit",
        ] {
            let (mut app, _) = fake::app();
            app.key(fake::key('*'));
            app.screen=match name{
    "source-tab"=>{app.inspector_tab=kyubi_tui::workspace_inspector::InspectorTab::Source;Screen::Review},
    "review-tab"=>{app.inspector_tab=kyubi_tui::workspace_inspector::InspectorTab::Review;Screen::Review},
    "nerd-icons"=>{app.nerd_icons=true;Screen::Review},
    "ascii"=>{app.utf8=false;app.no_color=true;app.nerd_icons=true;Screen::Review},
    "inspector"=>Screen::Inspector{scroll:0},
    "tree"=>{app.connection_focus=true;app.tree_cursor=3;Screen::Review},
    "templates"=>Screen::Templates{key:app.current_key().unwrap(),names:vec!["tank-v1".into()],cursor:1},
    "capture-template"=>Screen::CaptureTemplate{key:app.current_key().unwrap(),name:"tank-v1".into()},
    "template-preview"=>{
        let mut source=app.draft.as_ref().unwrap().clone();let key=kyubi_context::mapping_workspace::SignalKey::of_row(&source.review().entries()[0].row).unwrap();source.answer_row(&key,kyubi_context::mapping_rules::MappingStatus::Confirmed).unwrap();
        let pattern=kyubi_context::mapping_template::capture(&source,&key,"tank-v1").unwrap();let target=kyubi_context::mapping_workspace::SignalKey::of_row(&app.draft.as_ref().unwrap().review().entries()[2].row).unwrap();let proposal=kyubi_context::mapping_template::propose(app.draft.as_ref().unwrap(),&pattern,&target).unwrap();let text=kyubi_tui::workspace::template_text(&proposal);Screen::TemplatePreview{proposal,text,scroll:0}
    },
    "connections"=>{app.draft=None;app.browsed.clear();app.connection_focus=true;app.message="Choose a connection and press Enter to browse metadata. No live readings.".into();Screen::Review},
    "bulk"=>Screen::Bulk{action:5},
    "bulk-confirm"=>Screen::BulkConfirm{action:0},
    "bulk-fields"=>{let mut f=kyubi_tui::bulk_form::BulkForm::new(app.draft.as_ref().unwrap().shared_fields());f.fields[1].edit=kyubi_context::mapping_workspace::FieldEdit::Set("simulation".into());f.fields[3].edit=kyubi_context::mapping_workspace::FieldEdit::Set("opc-simulator".into());f.cursor=3;Screen::BulkFields(f)},
    "bulk-fields-preview"=>{let mut f=kyubi_tui::bulk_form::BulkForm::new(app.draft.as_ref().unwrap().shared_fields());f.fields[1].edit=kyubi_context::mapping_workspace::FieldEdit::Set("simulation".into());f.fields[3].edit=kyubi_context::mapping_workspace::FieldEdit::Set("opc-simulator".into());let plan=app.draft.as_ref().unwrap().preview_shared_edits(f.fields.clone()).unwrap();Screen::BulkFieldsConfirm{form:f,plan,scroll:0}},
    "apply"=>Screen::Apply{text:"Whole workspace: 4 rows (includes hidden rows)\nCollection: 4 enabled\nMapping: 4 Yes; publication: 4 eligible\nRestart required.".into(),scroll:0},
    "help"=>{app.help=true;Screen::Review},
    "problem"=>Screen::Problem{text:"Stored mapping changed. Tags that would be lost:\n  - TK201.Level\nNo revision was stored. Edits are retained. Esc: back".into(),scroll:0},
    "search"=>Screen::Search("u200".into()),
    "edit"=>Screen::Edit{key:app.current_key().unwrap(),field:1,value:"level".into(),editing:true},
    _=>Screen::Review};
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| app.render(f)).unwrap();
            let expected_bg = kyubi_tui::theme::Theme::new(app.no_color, app.utf8)
                .surface()
                .bg
                .unwrap_or(Color::Reset);
            let cells = &terminal.backend().buffer().content;
            assert!(
                cells.iter().enumerate().all(|(index, cell)| {
                    use unicode_width::UnicodeWidthStr;
                    // Ratatui resets the continuation cell of a wide grapheme. It is
                    // not painted separately by the terminal backend.
                    cell.bg == expected_bg
                        || (index % width as usize > 0
                            && cell.symbol() == " "
                            && cells[index - 1].symbol().width() > 1)
                }),
                "background mismatch in {name} at {width}x{height}"
            );
            let content = kyubi_tui::render::plain_text(terminal.backend().buffer());
            if name == "ascii" {
                assert!(!content.contains(['▸', '▾', '│', '└', '├', '\u{f1e6}']));
            }
            if name == "tree" || name == "review" {
                assert!(content.contains('└'));
            }
            assert_snapshot(
                &format!("workspace-{name}-{width}x{height}.snap"),
                terminal.backend().buffer(),
            );
        }
    }
    let (mut app, _) = fake::app();
    app.no_color = true;
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| app.render(f)).unwrap();
    let buffer = terminal.backend().buffer();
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
            .any(|c| c.modifier.contains(Modifier::REVERSED))
    );
    assert_snapshot("workspace-no-color-80x24.snap", buffer);
}
fn assert_snapshot(name: &str, buffer: &Buffer) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    let actual = snapshot(buffer);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &actual).unwrap();
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    assert_eq!(actual, expected, "{}", path.display());
}

#[test]
fn configure_opens_settings_with_visible_loading_at_both_sizes() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    for (width, height) in [(80, 24), (160, 50)] {
        let (mut app, state) = fake::app();
        app.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
        assert!(state.lock().unwrap().settings_started);
        assert!(matches!(app.screen, Screen::Settings(_)));
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.render(f)).unwrap();
        let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
        assert!(text.contains("Loading settings"));
        assert!(text.contains("Configuration settings"));
        assert!(!app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(matches!(app.screen, Screen::Settings(_)));
    }
}
