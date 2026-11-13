//! Key handling unit tests — one per ADR-listed key.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_tui::App;
use kyubi_tui::app::{Action, Screen};

fn make_row(i: usize, status: &str) -> RawMappingRow {
    RawMappingRow {
        row: i,
        slot_aliases: Default::default(),
        device: "PLC1".into(),
        address: format!("TK{i:03}.LEVEL"),
        equipment: format!("TK-{i:03}"),
        signal: "level".into(),
        uom: String::new(),
        uom_ucum: String::new(),
        min: String::new(),
        max: String::new(),
        status: status.into(),
        display_name: String::new(),
        tag_name: String::new(),
        equipment_class: "tank".into(),
        signal_property: String::new(),
        reason: String::new(),
        guessed: String::new(),
        not_found: String::new(),
        confidence: "High".into(),
        confidence_reason: String::new(),
        cells: Default::default(),
        extra: vec![],
    }
    .with_cells([
        ("site", "S1".into()),
        ("area", "salts".into()),
        ("unit", "T101".into()),
        ("batch_role", String::new()),
    ])
}

fn test_session() -> ReviewSession {
    let rows = (1..=5).map(|i| make_row(i, "suggested")).collect();
    ReviewSession::new(rows, vec![], schema_fixture::schema())
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn shift_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::SHIFT)
}
fn ctrl_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}

#[test]
fn j_moves_cursor_down() {
    let mut app = App::new(test_session());
    assert_eq!(app.list_cursor, 0);
    app.handle_key(key(KeyCode::Char('j')));
    assert_eq!(app.list_cursor, 1);
}

#[test]
fn k_moves_cursor_up() {
    let mut app = App::new(test_session());
    app.list_cursor = 2;
    app.handle_key(key(KeyCode::Char('k')));
    assert_eq!(app.list_cursor, 1);
}

#[test]
fn down_arrow_moves_cursor() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.list_cursor, 1);
}

#[test]
fn up_arrow_moves_cursor() {
    let mut app = App::new(test_session());
    app.list_cursor = 3;
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.list_cursor, 2);
}

#[test]
fn j_clamps_at_bottom() {
    let mut app = App::new(test_session());
    for _ in 0..20 {
        app.handle_key(key(KeyCode::Char('j')));
    }
    assert_eq!(app.list_cursor, 4); // 5 rows, 0-indexed
}

#[test]
fn k_clamps_at_top() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('k')));
    assert_eq!(app.list_cursor, 0);
}

#[test]
fn enter_opens_detail() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Enter));
    assert!(matches!(app.screen, Screen::Detail { .. }));
}

#[test]
fn esc_from_detail_returns_to_list() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.screen, Screen::List));
}

#[test]
fn f_opens_filter_dialog() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('f')));
    assert!(matches!(app.screen, Screen::Filter { .. }));
}

#[test]
fn slash_opens_filter_on_text_field() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('/')));
    assert!(
        matches!(&app.screen, Screen::Filter { field, draft_cells, .. } if *field == 3 + draft_cells.len())
    );
    app.handle_key(key(KeyCode::Char('x')));
    assert!(matches!(&app.screen, Screen::Filter { draft_text, .. } if draft_text == "x"));
}

#[test]
fn esc_from_filter_returns_to_list() {
    let mut app = App::new(test_session());
    app.screen = Screen::Filter {
        draft_status: None,
        draft_confidence: None,
        draft_equipment: String::new(),
        draft_cells: vec![],
        draft_text: String::new(),
        field: 0,
    };
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.screen, Screen::List));
}

#[test]
fn y_answers_yes_on_list() {
    let mut app = App::new(test_session());
    let view = app.sorted_view();
    let idx = view[0].session_idx;
    app.handle_key(key(KeyCode::Char('y')));
    let answer = app.session.entries()[idx].answer;
    assert_eq!(answer, Some(MappingStatus::Confirmed));
}

#[test]
fn n_answers_no_on_list() {
    let mut app = App::new(test_session());
    let view = app.sorted_view();
    let idx = view[0].session_idx;
    app.handle_key(key(KeyCode::Char('n')));
    let answer = app.session.entries()[idx].answer;
    assert_eq!(answer, Some(MappingStatus::Ignore));
}

#[test]
fn y_answers_yes_on_detail() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(
        app.session.entries()[0].answer,
        Some(MappingStatus::Confirmed)
    );
}

#[test]
fn n_answers_no_on_detail() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Char('n')));
    assert_eq!(app.session.entries()[0].answer, Some(MappingStatus::Ignore));
}

#[test]
fn tab_in_detail_moves_to_next_field() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(app.screen, Screen::Detail { field: 1, .. }));
}

#[test]
fn shift_tab_in_detail_moves_to_prev_field() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 2,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(shift_key(KeyCode::BackTab));
    assert!(matches!(app.screen, Screen::Detail { field: 1, .. }));
}

#[test]
fn tab_in_detail_wraps() {
    let mut app = App::new(test_session());
    let n = app.detail_editable().len();
    app.screen = Screen::Detail {
        session_idx: 0,
        field: n - 1,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(app.screen, Screen::Detail { field: 0, .. }));
}

#[test]
fn e_enters_edit_mode_in_detail() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: false,
        edit_buf: String::new(),
    };
    app.handle_key(key(KeyCode::Char('e')));
    assert!(matches!(app.screen, Screen::Detail { editing: true, .. }));
}

#[test]
fn esc_cancels_edit_in_detail() {
    let mut app = App::new(test_session());
    app.screen = Screen::Detail {
        session_idx: 0,
        field: 0,
        editing: true,
        edit_buf: "hello".into(),
    };
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.screen, Screen::Detail { editing: false, .. }));
}

#[test]
fn enter_in_filter_applies_and_returns_to_list() {
    let mut app = App::new(test_session());
    app.screen = Screen::Filter {
        draft_status: None,
        draft_confidence: None,
        draft_equipment: "tank".into(),
        draft_cells: vec![],
        draft_text: String::new(),
        field: 0,
    };
    app.handle_key(key(KeyCode::Enter));
    assert!(matches!(app.screen, Screen::List));
    assert_eq!(app.filter.equipment_class.as_deref(), Some("tank"));
}

#[test]
fn q_returns_quit_action() {
    let mut app = App::new(test_session());
    let action = app.handle_key(key(KeyCode::Char('q')));
    assert_eq!(action, Some(Action::Quit));
}

#[test]
fn ctrl_c_returns_quit_action() {
    let mut app = App::new(test_session());
    let action = app.handle_key(ctrl_key(KeyCode::Char('c')));
    assert_eq!(action, Some(Action::Quit));
}

#[test]
fn tab_in_filter_cycles_field() {
    let mut app = App::new(test_session());
    app.screen = Screen::Filter {
        draft_status: None,
        draft_confidence: None,
        draft_equipment: String::new(),
        draft_cells: vec![],
        draft_text: String::new(),
        field: 0,
    };
    app.handle_key(key(KeyCode::Tab));
    assert!(matches!(app.screen, Screen::Filter { field: 1, .. }));
}

#[test]
fn a_key_shows_confirm_screen() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(app.screen, Screen::Confirm { .. }));
}

#[test]
fn confirm_y_returns_to_list() {
    let mut app = App::new(test_session());
    app.screen = Screen::Confirm {
        text: "Apply? [y/n]".to_owned(),
    };
    app.handle_key(key(KeyCode::Char('y')));
    assert!(matches!(app.screen, Screen::List));
}

#[test]
fn confirm_n_returns_to_list() {
    let mut app = App::new(test_session());
    app.screen = Screen::Confirm {
        text: "Apply? [y/n]".to_owned(),
    };
    app.handle_key(key(KeyCode::Char('n')));
    assert!(matches!(app.screen, Screen::List));
}

#[test]
fn s_key_on_nonexistent_draft_shows_error() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('s')));
    assert!(
        app.status_message.is_some(),
        "expected a status message after save on nonexistent draft"
    );
}

#[test]
fn help_preserves_the_current_screen_and_consumes_review_keys() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Char('f')));
    app.handle_key(key(KeyCode::Char('?')));
    assert!(app.help_visible);
    app.handle_key(key(KeyCode::Char('y')));
    assert_eq!(app.session.counts().edited, 0);
    app.handle_key(key(KeyCode::Esc));
    assert!(!app.help_visible);
    assert!(matches!(app.screen, Screen::Filter { .. }));
    app.handle_key(key(KeyCode::Char('?')));
    app.handle_key(key(KeyCode::Char('?')));
    assert!(!app.help_visible);
}

#[test]
fn question_mark_still_types_into_an_active_detail_edit() {
    let mut app = App::new(test_session());
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Char('e')));
    app.handle_key(key(KeyCode::Char('?')));
    assert!(!app.help_visible);
    assert!(matches!(app.screen, Screen::Detail { ref edit_buf, .. } if edit_buf.ends_with('?')));
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
