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
            kind: Default::default(),
            default: None,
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
fn existing_connection_edit_uses_declared_fields_and_keeps_identity_read_only() {
    let (mut shell, state) = shell();
    let mut model = adapter();
    let mut identity = model.fields[0].clone();
    identity.id = "identity".into();
    identity.label = "Identity".into();
    model.fields.insert(0, identity);
    let draft = kyubi_core::connection_setup::SetupDraft {
        adapter: model.id.clone(),
        values: [
            ("identity".into(), "stable".into()),
            ("tenant".into(), "plant".into()),
        ]
        .into(),
    };
    state.lock().unwrap().setup_adapters = vec![model];
    state.lock().unwrap().setup_edit = Some((draft, vec!["identity".into()]));
    shell.configure.connections = vec![kyubi_core::mapping_workspace::WorkspaceConnection {
        id: kyubi_core::DeviceId::new("business").unwrap(),
        description: "Business source".into(),
    }];
    shell.key(key(KeyCode::Char('E')));
    assert!(text(&mut shell, 80, 24).contains("Edit connection"));
    assert!(text(&mut shell, 160, 50).contains("Identity [fixed]"));
    shell.key(key(KeyCode::Backspace));
    assert!(text(&mut shell, 100, 28).contains("read-only"));
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    let tested = state.lock().unwrap().setup_tested.clone().unwrap();
    assert_eq!(tested.values["identity"], "stable");
    assert_eq!(tested.values["tenant"], "plant2");
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Esc));
    assert!(!state.lock().unwrap().setup_confirmed);
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
}

#[test]
fn existing_fixed_values_have_wrapped_scrollable_details_at_both_sizes() {
    for (width, height) in [(80, 24), (160, 50)] {
        let (mut shell, state) = shell();
        let mut model = adapter();
        model.fields[0].max_bytes = std::num::NonZeroUsize::new(2048).unwrap();
        let draft = kyubi_core::connection_setup::SetupDraft {
            adapter: model.id.clone(),
            values: [("tenant".into(), format!("{}TAIL", "segment/".repeat(80)))].into(),
        };
        state.lock().unwrap().setup_adapters = vec![model];
        state.lock().unwrap().setup_edit = Some((draft, vec!["tenant".into()]));
        shell.configure.connections = vec![kyubi_core::mapping_workspace::WorkspaceConnection {
            id: kyubi_core::DeviceId::new("business").unwrap(),
            description: "Business source".into(),
        }];
        shell.key(key(KeyCode::Char('E')));
        shell.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        assert!(text(&mut shell, width, height).contains("Setting details"));
        let mut accessible = false;
        for _ in 0..20 {
            if text(&mut shell, width, height).contains("TAIL") {
                accessible = true;
                break;
            }
            shell.key(key(KeyCode::PageDown));
        }
        assert!(accessible, "complete fixed value must be accessible");
        shell.key(key(KeyCode::Esc));
        assert!(state.lock().unwrap().setup_tested.is_none());
        assert!(!state.lock().unwrap().setup_confirmed);
    }
}

#[test]
fn edit_mode_does_not_require_an_adapter_to_lock_a_visible_field() {
    let (mut shell, state) = shell();
    let model = adapter();
    state.lock().unwrap().setup_edit = Some((
        kyubi_core::connection_setup::SetupDraft {
            adapter: model.id,
            values: [("tenant".into(), "plant".into())].into(),
        },
        Vec::new(),
    ));
    shell.configure.connections = vec![kyubi_core::mapping_workspace::WorkspaceConnection {
        id: kyubi_core::DeviceId::new("business").unwrap(),
        description: "Business source".into(),
    }];
    shell.key(key(KeyCode::Char('E')));
    assert!(text(&mut shell, 80, 24).contains("Edit connection"));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert!(!state.lock().unwrap().setup_confirmed);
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

#[test]
fn typed_defaults_choices_and_references_use_the_common_configure_form() {
    use kyubi_core::connection_setup::{SetupOption, SetupValueKind};
    let (mut shell, state) = shell();
    let make = |id: &str, label: &str, kind, default: Option<&str>| SetupField {
        id: id.into(),
        label: label.into(),
        help: format!("Configure {label}"),
        required: true,
        max_bytes: std::num::NonZeroUsize::new(128).unwrap(),
        kind,
        default: default.map(str::to_owned),
    };
    {
        let mut state = state.lock().unwrap();
        let adapter = &mut state.setup_adapters[0];
        adapter.fields[0].default = Some("plant".into());
        adapter.fields.push(make(
            "poll",
            "Poll interval",
            SetupValueKind::Unsigned {
                min: 10,
                max: 100,
                unit: "milliseconds".into(),
            },
            Some("25"),
        ));
        adapter.fields.push(make(
            "enabled",
            "Collection enabled",
            SetupValueKind::Boolean,
            Some("false"),
        ));
        adapter.fields.push(make(
            "mode",
            "Delivery mode",
            SetupValueKind::Choice {
                options: vec![
                    SetupOption {
                        value: "batch".into(),
                        label: "Batched readings".into(),
                    },
                    SetupOption {
                        value: "stream".into(),
                        label: "Streaming readings".into(),
                    },
                ],
            },
            Some("batch"),
        ));
        adapter.fields.push(make(
            "credential",
            "Credential reference",
            SetupValueKind::Reference,
            Some("env:FIXTURE_TOKEN"),
        ));
    }
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for (width, height) in [(80, 24), (160, 50)] {
        let rendered = text(&mut shell, width, height);
        assert!(rendered.contains("plant"));
        assert!(rendered.contains("Off"));
        assert!(rendered.contains("Batched readings"));
    }
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Backspace));
    shell.key(key(KeyCode::Backspace));
    shell.key(key(KeyCode::Char('9')));
    shell.key(key(KeyCode::Enter));
    assert!(state.lock().unwrap().setup_tested.is_none());
    assert!(text(&mut shell, 100, 28).contains("Poll interval:"));
    shell.key(key(KeyCode::Backspace));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Char('5')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["poll"],
        "25"
    );
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Right));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Test these exact settings"));
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Right));
    assert!(text(&mut shell, 100, 28).contains("Streaming readings"));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    {
        let state = state.lock().unwrap();
        let tested = state.setup_tested.as_ref().unwrap();
        assert_eq!(tested.values["enabled"], "true");
        assert_eq!(tested.values["mode"], "stream");
        assert_eq!(tested.values["credential"], "env:FIXTURE_TOKEN");
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert!(state.lock().unwrap().setup_confirmed);
}

#[test]
fn a_file_candidate_opens_the_same_form_without_a_successful_test_or_approval() {
    let adapter = adapter();
    let mut candidate = adapter.initial_draft().unwrap();
    candidate.values.insert("tenant".into(), "plant".into());
    let state = Arc::new(Mutex::new(fake::State {
        setup_adapters: vec![adapter],
        setup_initial: Some(candidate.clone()),
        ..Default::default()
    }));
    let mut shell = Shell::new(
        Box::new(fake::Fake {
            state: state.clone(),
            initial: None,
        }),
        Theme::new(false, true),
    );
    assert!(matches!(shell.configure.screen, Screen::Setup(_)));
    assert!(text(&mut shell, 80, 24).contains("plant"));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Test these exact settings"));
    assert!(state.lock().unwrap().setup_tested.is_none());
    assert!(!state.lock().unwrap().setup_confirmed);
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref(),
        Some(&candidate)
    );
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert!(state.lock().unwrap().setup_confirmed);
}

#[test]
fn long_declared_forms_keep_the_selected_setting_visible_at_both_terminal_sizes() {
    let mut form = adapter();
    form.fields = (0..24)
        .map(|index| SetupField {
            id: format!("setting_{index}"),
            label: format!("Setting {index}"),
            help: format!("Help for setting {index}. This explanation deliberately wraps across several rows so the keyboard actions must stay visible below the status panel."),
            required: true,
            max_bytes: std::num::NonZeroUsize::new(8).unwrap(),
            kind: Default::default(),
            default: Some("value".into()),
        })
        .collect();
    let state = Arc::new(Mutex::new(fake::State {
        setup_adapters: vec![form],
        ..Default::default()
    }));
    let mut shell = Shell::new(
        Box::new(fake::Fake {
            state,
            initial: None,
        }),
        Theme::new(false, true),
    );
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for _ in 0..23 {
        shell.key(key(KeyCode::Tab));
    }
    for (width, height) in [(80, 24), (160, 50)] {
        let rendered = text(&mut shell, width, height);
        assert!(rendered.contains("Setting 23"));
        assert!(rendered.contains("Help for setting 23"));
        assert!(rendered.contains("Enter Test"));
        assert!(rendered.contains("Ctrl+R Review"));
        assert!(rendered.contains("Esc Back"));
    }
    shell.key(key(KeyCode::Tab));
    assert!(text(&mut shell, 80, 24).contains("Setting 0"));
}

#[test]
fn multiline_review_values_keep_distinct_labelled_lines() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_review_details = Some(vec![(
        "Timing".into(),
        "Publishing: 250 ms\nGap heartbeat: 7 s".into(),
    )]);
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for ch in "plant".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Enter));
    shell.tick();
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    for (width, height) in [(80, 24), (160, 50)] {
        let rendered = text(&mut shell, width, height);
        assert!(
            rendered
                .lines()
                .any(|line| line.contains("Publishing: 250 ms") && !line.contains("Gap heartbeat"))
        );
        assert!(
            rendered
                .lines()
                .any(|line| line.contains("Gap heartbeat: 7 s") && !line.contains("Publishing"))
        );
        assert!(rendered.contains("y Confirm reviewed action"));
    }
}

#[test]
fn focused_source_settings_use_owner_fields_and_full_context_at_both_sizes() {
    for (width, height) in [(80, 24), (160, 50)] {
        let (mut shell, state) = shell();
        let model = adapter();
        state.lock().unwrap().source_edit = Some(kyubi_core::connection_setup::SettingsEditor {
            adapter: model.clone(),
            draft: kyubi_core::connection_setup::SetupDraft {
                adapter: model.id,
                values: [("tenant".into(), "plant".into())].into(),
            },
            context: kyubi_core::connection_setup::SetupReport {
                summary: "Edit resource settings".into(),
                details: vec![(
                    "Resource (fixed)".into(),
                    format!("{}TAIL", "resource/".repeat(90)),
                )],
            },
        });
        shell.configure.draft = Some(fake::draft());
        shell.configure.connection_focus = false;
        let source = shell.configure.current_key().unwrap();
        shell.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
        assert!(matches!(shell.configure.screen, Screen::Setup(_)));
        assert_eq!(
            state.lock().unwrap().source_requested.as_ref(),
            Some(&source)
        );
        assert!(text(&mut shell, width, height).contains("Tenant reference"));
        shell.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        let mut full = false;
        for _ in 0..30 {
            if text(&mut shell, width, height).contains("TAIL") {
                full = true;
                break;
            }
            shell.key(key(KeyCode::PageDown));
        }
        assert!(full, "full immutable context remains accessible");
        shell.key(key(KeyCode::Esc));
        shell.key(key(KeyCode::Char('2')));
        shell.key(key(KeyCode::Enter));
        shell.tick();
        assert_eq!(
            state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
            "plant2"
        );
        shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        shell.key(key(KeyCode::Esc));
        assert!(!state.lock().unwrap().setup_confirmed);
    }
}
