//! The normal Configure entry renders arbitrary registered adapter fields.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_core::connection_setup::{SetupAdapter, SetupField};
use kyubi_tui::{shell::Shell, theme::Theme, workspace::Screen};
use std::sync::{Arc, Mutex};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn adapter() -> SetupAdapter {
    SetupAdapter {
        id: "independent-crm".into(),
        label: "Business fixture".into(),
        description: "Read-only fixture adapter".into(),
        fields: vec![SetupField {
            id: "tenant".into(),
            label: "Tenant reference".into(),
            help: "Choose the source tenant".into(),
            required: true,
            max_bytes: std::num::NonZeroUsize::new(8).unwrap(),
        }],
        actions: Vec::new(),
    }
}
fn shell() -> (Shell, Arc<Mutex<fake::State>>) {
    let state = Arc::new(Mutex::new(fake::State {
        setup_adapters: vec![adapter()],
        ..Default::default()
    }));
    let shell = Shell::new(
        Box::new(fake::Fake {
            state: state.clone(),
            initial: None,
        }),
        Theme::new(false, true),
    );
    (shell, state)
}
fn text(shell: &mut Shell, width: u16, height: u16) -> String {
    let mut terminal =
        ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    kyubi_tui::render::plain_text(terminal.backend().buffer())
}
#[test]
fn arbitrary_business_fields_test_and_confirm_through_normal_configure_entry() {
    let (mut shell, state) = shell();
    shell.key(key(KeyCode::Char('A')));
    assert!(text(&mut shell, 100, 28).contains("Business fixture"));
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 100, 28).contains("Tenant reference"));
    assert!(!text(&mut shell, 100, 28).contains("OPC UA endpoint"));
    shell.key(key(KeyCode::Enter));
    assert!(state.lock().unwrap().setup_tested.is_none());
    for ch in "plant".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 100, 28).contains("Testing connection"));
    assert!(!state.lock().unwrap().setup_confirmed);
    shell.tick();
    assert!(text(&mut shell, 100, 28).contains("Business fixture reachable"));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Review business fixture"));
    shell.key(key(KeyCode::Char('y')));
    assert!(state.lock().unwrap().setup_confirmed);
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "plant"
    );
}
#[test]
fn edits_invalidate_test_and_input_is_bounded_without_dropping_unicode() {
    let (mut shell, state) = shell();
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for ch in "温度ABCDX".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "温度AB"
    );
    shell.key(key(KeyCode::Backspace));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Test these exact settings"));
    shell.key(key(KeyCode::Char('y')));
    assert!(!state.lock().unwrap().setup_confirmed);
}
#[test]
fn duplicate_registration_fails_closed_and_small_terminal_renders() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters.push(adapter());
    shell.key(key(KeyCode::Char('A')));
    assert!(text(&mut shell, 100, 28).contains("duplicate installed adapter"));
    text(&mut shell, 35, 10);
    shell.key(key(KeyCode::Enter));
    assert!(state.lock().unwrap().setup_tested.is_none());
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
}

#[test]
fn existing_clean_mapping_can_review_but_unsaved_mapping_edits_block_setup() {
    for dirty in [false, true] {
        let (mut shell, state) = shell();
        shell.configure.draft = Some(fake::draft());
        shell.configure.dirty = dirty;
        shell.key(key(KeyCode::Char('A')));
        shell.key(key(KeyCode::Enter));
        shell.key(key(KeyCode::Char('x')));
        shell.key(key(KeyCode::Enter));
        shell.tick();
        shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        let rendered = text(&mut shell, 100, 28);
        if dirty {
            assert!(rendered.contains("Resolve the existing mapping draft"));
        } else {
            assert!(rendered.contains("Review business fixture"));
        }
        assert!(!state.lock().unwrap().setup_confirmed);
    }
}

#[test]
fn local_preparation_requires_its_own_review_and_is_not_a_successful_connection_test() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].actions =
        vec![kyubi_core::connection_setup::SetupAction {
            id: "prepare".into(),
            label: "Prepare identity".into(),
        }];
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    shell.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Prepare identity"));
    shell.key(key(KeyCode::Char('y')));
    assert!(!state.lock().unwrap().setup_action_started);
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 100, 28).contains(&"ab".repeat(32)));
    shell.key(key(KeyCode::Esc));
    assert!(!state.lock().unwrap().setup_action_started);
    shell.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('y')));
    assert!(state.lock().unwrap().setup_action_started);
    shell.tick();
    assert!(text(&mut shell, 100, 28).contains("fixture/own/cert.der"));
    shell.key(key(KeyCode::Esc));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Test these exact settings"));
    assert!(!state.lock().unwrap().setup_confirmed);
}

#[test]
fn leaving_approved_preparation_keeps_quit_guard_until_background_completion() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].actions =
        vec![kyubi_core::connection_setup::SetupAction {
            id: "prepare".into(),
            label: "Prepare identity".into(),
        }];
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    shell.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('y')));
    shell.key(key(KeyCode::Esc));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(text(&mut shell, 100, 28).contains("Wait for approved local preparation"));
    shell.tick();
    assert!(state.lock().unwrap().setup_action_completed);
    assert!(shell.key(key(KeyCode::Char('q'))));
}
