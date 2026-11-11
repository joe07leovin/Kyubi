//! Workspace actions are scoped by identity; terminal/controller tests use ports.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use fake::*;
use kyubi_context::mapping_review::approval_counts;
use kyubi_context::mapping_workspace::WorkspaceLoad;
use kyubi_tui::workspace::Screen;
fn press(app: &mut kyubi_tui::workspace::WorkspaceApp, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn filtered_bulk_changes_collection_without_approving_and_single_answer_is_row_category() {
    let (mut a, _) = app();
    a.filter.text = Some("temperature".into());
    a.key(key('*'));
    a.key(key('b'));
    press(&mut a, KeyCode::Enter);
    assert!(matches!(a.screen, Screen::BulkConfirm { action: 0, .. }));
    a.key(key('y'));
    assert_eq!(a.draft.as_ref().unwrap().collection().len(), 2);
    assert_eq!(a.draft.as_ref().unwrap().review().counts().yes, 0);
    a.key(key('y'));
    assert_eq!(
        approval_counts(a.draft.as_ref().unwrap().review()),
        (1, 0, 0)
    );
    a.key(key('n'));
    assert_eq!(a.draft.as_ref().unwrap().collection().len(), 2);
}
#[test]
fn hidden_selection_is_explicit_and_multi_field_cancel_returns_without_edits() {
    let (mut a, _) = app();
    a.key(key('*'));
    a.filter.text = Some("temperature".into());
    assert_eq!(a.hidden_selection(), 2);
    a.key(key('b'));
    for _ in 0..5 {
        press(&mut a, KeyCode::Down);
    }
    press(&mut a, KeyCode::Enter);
    assert!(matches!(a.screen, Screen::BulkFields(_)));
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Enter);
    for c in "u900".chars() {
        a.key(key(c));
    }
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Enter);
    for c in "opc-simulator".chars() {
        a.key(key(c));
    }
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::F(2));
    assert!(matches!(&a.screen,Screen::BulkFieldsConfirm{plan,..} if plan.targets().len()==4));
    press(&mut a, KeyCode::Esc);
    assert!(matches!(a.screen, Screen::BulkFields(_)));
    assert_eq!(
        a.draft.as_ref().unwrap().review().entries()[0]
            .row
            .cell("unit"),
        "u200"
    );
    press(&mut a, KeyCode::F(2));
    a.key(key('y'));
    assert!(
        a.draft
            .as_ref()
            .unwrap()
            .review()
            .entries()
            .iter()
            .all(|e| e.row.cell("unit") == "u900" && e.row.equipment == "opc-simulator")
    );
    assert_eq!(a.draft.as_ref().unwrap().review().counts().yes, 0);
    assert!(a.draft.as_ref().unwrap().collection().is_empty());
}

#[test]
fn select_all_toggles_visible_selection_and_clear_removes_hidden_selection() {
    let (mut a, _) = app();
    a.key(key('*'));
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 4);
    a.key(key('*'));
    assert!(a.draft.as_ref().unwrap().selected().is_empty());
    a.key(key('*'));
    a.filter.text = Some("temperature".into());
    a.key(key('*'));
    assert_eq!(a.hidden_selection(), 2);
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 2);
    a.filter.text = Some("not-a-signal".into());
    a.key(key('*'));
    assert_eq!(a.hidden_selection(), 2);
    a.key(key('c'));
    let draft = a.draft.as_ref().unwrap();
    assert!(draft.selected().is_empty());
    assert!(draft.collection().is_empty());
    assert_eq!(draft.review().counts().yes, 0);
    assert!(!a.dirty);
}
#[test]
fn equipment_selection_uses_full_identity_and_semantic_editor_never_changes_source() {
    let (mut a, _) = app();
    a.cursor = 1;
    a.key(key('g'));
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 2);
    let before = a.current_key().unwrap();
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    for _ in 0..11 {
        press(&mut a, KeyCode::Backspace);
    }
    for c in "temp".chars() {
        a.key(key(c));
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(
        a.draft.as_ref().unwrap().review().entries()[1].row.signal,
        "temp"
    );
    assert_eq!(a.current_key().unwrap(), before);
}
#[test]
fn browse_is_nonblocking_cancel_preserves_draft_and_busy_edits_are_paused() {
    let (mut a, state) = app();
    let old = a.draft.as_ref().unwrap().base().clone();
    a.key(key('r'));
    assert!(a.busy);
    a.key(key('y'));
    assert_eq!(a.draft.as_ref().unwrap().review().counts().yes, 0);
    state.lock().unwrap().queued = Some(Ok(WorkspaceLoad {
        workspace: draft(),
        saved: false,
        notice: "new snapshot".into(),
    }));
    press(&mut a, KeyCode::Esc);
    a.tick();
    assert!(!a.busy);
    assert_eq!(a.draft.as_ref().unwrap().base(), &old);
    assert_eq!(state.lock().unwrap().cancels, 1);
    a.key(key('r'));
    state.lock().unwrap().queued = Some(Err("browse failed".into()));
    a.tick();
    assert_eq!(a.message, "browse failed");
    assert_eq!(a.draft.as_ref().unwrap().base(), &old);
}
#[test]
fn guarded_quit_save_errors_and_stale_apply_preserve_edits() {
    let (mut a, state) = app();
    a.key(key('y'));
    assert!(!a.key(key('q')));
    assert!(matches!(a.screen, Screen::Quit));
    press(&mut a, KeyCode::Esc);
    state.lock().unwrap().fail_save = true;
    a.key(key('s'));
    assert!(a.dirty);
    state.lock().unwrap().fail_apply = true;
    a.filter.text = Some("temperature".into());
    a.key(key('a'));
    assert!(matches!(&a.screen,Screen::Apply{text,..} if text.contains("4 rows")));
    a.key(key('y'));
    assert!(a.dirty);
    assert_eq!(a.draft.as_ref().unwrap().review().counts().yes, 1);
    assert_eq!(state.lock().unwrap().applies, 0);
    assert!(matches!(a.screen, Screen::Problem { .. }));
    a.key(key('y'));
    assert_eq!(state.lock().unwrap().applies, 0);
    press(&mut a, KeyCode::Esc);
    state.lock().unwrap().fail_save = false;
    a.key(key('s'));
    assert!(!a.dirty);
    assert!(a.key(key('q')));
}
#[test]
fn applied_but_unsaved_draft_still_has_quit_guard_and_help_never_mutates() {
    let (mut a, state) = app();
    a.key(key('?'));
    a.key(key('y'));
    assert_eq!(a.draft.as_ref().unwrap().review().counts().yes, 0);
    press(&mut a, KeyCode::Esc);
    state.lock().unwrap().not_saved_after_apply = true;
    a.key(key('a'));
    a.key(key('y'));
    assert!(a.dirty);
    assert!(!a.key(key('q')));
    assert!(matches!(a.screen, Screen::Quit));
}

#[test]
fn reviewed_pattern_capture_and_target_acceptance_keep_new_answers_not_sure() {
    let (mut a, state) = app();
    a.key(key('y'));
    a.cursor = 1;
    a.key(key('y'));
    a.cursor = 0;
    a.key(key('t'));
    press(&mut a, KeyCode::Enter);
    for c in "tank-v1".chars() {
        a.key(key(c));
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(state.lock().unwrap().patterns.len(), 1);
    a.cursor = 2;
    let target = a.current_key().unwrap();
    a.draft
        .as_mut()
        .unwrap()
        .edit_row(
            &target,
            kyubi_context::mapping_workspace::RowField::new("signal", "Signal"),
            "unknown",
        )
        .unwrap();
    a.key(key('t'));
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    assert!(matches!(a.screen, Screen::TemplatePreview { .. }));
    a.key(key('y'));
    let w = a.draft.as_ref().unwrap();
    assert_eq!(w.review().entries()[2].row.signal, "level");
    assert_eq!(w.review().counts().yes, 2);
    assert_eq!(
        w.review().entries()[2].status(),
        kyubi_context::mapping_rules::MappingStatus::Suggested
    );
    assert!(w.collection().is_empty());
}

#[test]
fn ten_thousand_rows_render_in_fixed_terminal_buffer_and_keep_hidden_selection_explicit() {
    use kyubi_context::mapping_review::ReviewSession;
    use kyubi_context::mapping_revision::ExportMetadata;
    use kyubi_context::mapping_workspace::{MappingWorkspace, WorkspaceBase};
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    let mut sources = Vec::new();
    let mut rows = Vec::new();
    for i in 0..10000 {
        let c = SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture-adapter".into(),
            address: ChannelAddress::new(format!("nsu=urn:line;s=u{}.{}", i / 2, i)).unwrap(),
            encoding: PayloadEncoding::F64Be,
        };
        rows.push(
            kyubi_context::mapping_rules::RawMappingRow {
                row: i + 2,
                device: "plc".into(),
                address: c.address.to_string(),
                equipment: "tk-201".into(),
                signal: format!("signal-{i}"),
                status: "suggested".into(),
                ..Default::default()
            }
            .with_cells([("unit", format!("u{}", i / 2))]),
        );
        sources.push(c);
    }
    let draft = MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        sources,
        vec![],
        WorkspaceBase {
            mapping: ExportMetadata {
                base_digest: "none".into(),
                captured_at: "2026-11-03".into(),
            },
            collection_digest: "a".repeat(64),
        },
    )
    .unwrap();
    let state = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
    let mut app = kyubi_tui::workspace::WorkspaceApp::new(Box::new(Fake {
        initial: Some(draft),
        state,
    }));
    app.key(key('*'));
    app.filter.text = Some("u4999".into());
    assert_eq!(app.hidden_selection(), 9998);
    for (width, height) in [(80, 24), (160, 50)] {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.render(f)).unwrap();
        assert_eq!(
            terminal.backend().buffer().content.len(),
            usize::from(width) * usize::from(height)
        );
        assert!(kyubi_tui::render::plain_text(terminal.backend().buffer()).contains("9998 hidden"));
    }
}

#[test]
fn tree_navigation_scopes_exact_ancestry_and_visible_selection_never_leaks_to_other_units() {
    let (mut a, _) = app();
    a.key(key('*'));
    press(&mut a, KeyCode::Tab);
    // Root, site, area, U200. The full parent path disambiguates repeated equipment names.
    for _ in 0..3 {
        press(&mut a, KeyCode::Down);
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.view().len(), 2);
    assert_eq!(a.hidden_selection(), 2);
    a.key(key('*'));
    assert_eq!(a.hidden_selection(), 2);
    a.key(key('*'));
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 2);
    assert_eq!(a.hidden_selection(), 0);
    a.key(key('b'));
    press(&mut a, KeyCode::Enter);
    a.key(key('y'));
    assert_eq!(a.draft.as_ref().unwrap().collection().len(), 2);
    assert!(
        a.draft
            .as_ref()
            .unwrap()
            .collection()
            .iter()
            .all(|s| s.address.as_str().contains("U200"))
    );
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Left);
    press(&mut a, KeyCode::Right);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.view().len(), 2);
    press(&mut a, KeyCode::Tab);
    for _ in 0..8 {
        press(&mut a, KeyCode::Up);
    }
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.view().len(), 4);
}
#[test]
fn inspector_is_scrollable_and_never_changes_review_or_collection() {
    let (mut a, _) = app();
    let before = a.draft.as_ref().unwrap().review().counts();
    a.key(key('i'));
    assert!(matches!(a.screen, Screen::Inspector { scroll: 0 }));
    press(&mut a, KeyCode::PageDown);
    assert!(matches!(a.screen, Screen::Inspector { scroll: 10 }));
    press(&mut a, KeyCode::Esc);
    assert!(matches!(a.screen, Screen::Review));
    assert_eq!(a.draft.as_ref().unwrap().review().counts(), before);
    assert!(a.draft.as_ref().unwrap().collection().is_empty());
}

#[test]
fn bulk_form_explicit_clear_keep_and_cancelled_text_never_mutate_before_confirmation() {
    use kyubi_context::mapping_workspace::FieldEdit;
    let (mut a, _) = app();
    a.key(key('*'));
    let before = a.draft.as_ref().unwrap().review().snapshot().rows;
    a.screen = Screen::BulkFields(kyubi_tui::bulk_form::BulkForm::new(
        a.draft.as_ref().unwrap().shared_fields(),
    ));
    a.key(key(' '));
    a.key(key('x'));
    press(&mut a, KeyCode::Esc);
    assert!(matches!(&a.screen,Screen::BulkFields(f) if f.fields[0].edit==FieldEdit::Keep));
    a.key(key('c'));
    a.key(key('k'));
    press(&mut a, KeyCode::F(2));
    assert!(matches!(&a.screen,Screen::BulkFields(f) if f.message.contains("no changes")));
    a.key(key('c'));
    press(&mut a, KeyCode::F(2));
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Esc);
    assert!(matches!(a.screen, Screen::Review));
    assert_eq!(a.draft.as_ref().unwrap().review().snapshot().rows, before);
}
#[test]
fn bulk_form_blank_set_refuses_and_single_editor_still_changes_only_one_row() {
    let (mut a, _) = app();
    a.key(key('*'));
    a.screen = Screen::BulkFields(kyubi_tui::bulk_form::BulkForm::new(
        a.draft.as_ref().unwrap().shared_fields(),
    ));
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Enter);
    assert!(
        matches!(&a.screen,Screen::BulkFields(f) if f.editing && f.message.contains("Empty input"))
    );
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Esc);
    press(&mut a, KeyCode::Enter);
    press(&mut a, KeyCode::Enter);
    for _ in 0..30 {
        press(&mut a, KeyCode::Backspace);
    }
    for c in "one-equipment".chars() {
        a.key(key(c));
    }
    press(&mut a, KeyCode::Enter);
    let rows = a.draft.as_ref().unwrap().review().entries();
    assert_eq!(rows[0].row.equipment, "one-equipment");
    assert_ne!(rows[1].row.equipment, "one-equipment");
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 4);
}

#[test]
fn tree_cannot_change_browse_target_while_a_metadata_request_is_in_flight() {
    let (mut a, io) = app();
    a.connection_focus = true;
    a.draft = None;
    press(&mut a, KeyCode::Enter);
    assert!(a.busy);
    press(&mut a, KeyCode::Enter);
    assert!(a.busy);
    assert_eq!(io.lock().unwrap().begins, 1);
    assert_eq!(io.lock().unwrap().cancels, 0);
    press(&mut a, KeyCode::Esc);
    assert!(!a.busy);
}

#[test]
fn inspector_tabs_and_expanded_tabs_preserve_selection_answers_and_collection() {
    use kyubi_tui::workspace_inspector::InspectorTab;
    let (mut a, _) = app();
    a.key(key('*'));
    let before = a.draft.as_ref().unwrap().review().snapshot().rows;
    a.key(key(']'));
    assert_eq!(a.inspector_tab, InspectorTab::Source);
    a.connection_focus = true;
    a.key(key(']'));
    assert_eq!(a.inspector_tab, InspectorTab::Review);
    a.key(key('i'));
    press(&mut a, KeyCode::Left);
    assert_eq!(a.inspector_tab, InspectorTab::Source);
    press(&mut a, KeyCode::Esc);
    a.key(key('['));
    assert_eq!(a.inspector_tab, InspectorTab::Meaning);
    assert_eq!(a.draft.as_ref().unwrap().review().snapshot().rows, before);
    assert_eq!(a.draft.as_ref().unwrap().selected().len(), 4);
    assert!(a.draft.as_ref().unwrap().collection().is_empty());
}
