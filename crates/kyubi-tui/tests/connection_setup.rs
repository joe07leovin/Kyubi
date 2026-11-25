//! The normal Configure entry renders arbitrary registered adapter fields.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupField};
use kyubi_tui::{shell::Shell, theme::Theme, workspace::Screen};
use std::sync::{Arc, Mutex};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn adapter() -> SetupAdapter {
    SetupAdapter {
        device_identity: Vec::new(),
        id: "independent-crm".into(),
        label: "Business fixture".into(),
        description: "Read-only fixture adapter".into(),
        fields: vec![SetupField {
            essential: None,
            draft: None,
            id: "tenant".into(),
            label: "Tenant reference".into(),
            help: "Choose the source tenant".into(),
            required: true,
            kind: Default::default(),
            default: None,
            max_bytes: std::num::NonZeroUsize::new(8).unwrap(),
            apply: None,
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
    let draft = kyubi_adapter_contract::connection_setup::SetupDraft {
        adapter: model.id.clone(),
        values: [
            ("identity".into(), "stable".into()),
            ("tenant".into(), "plant".into()),
        ]
        .into(),
    };
    state.lock().unwrap().setup_adapters = vec![model];
    state.lock().unwrap().setup_edit = Some((draft, vec!["identity".into()]));
    shell.configure.connections = vec![kyubi_context::mapping_workspace::WorkspaceConnection {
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
    assert!(text(&mut shell, 100, 28).contains("Discard entered settings?"));
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(shell.configure.screen, Screen::Review));
}

#[test]
fn existing_fixed_values_have_wrapped_scrollable_details_at_both_sizes() {
    for (width, height) in [(80, 24), (160, 50)] {
        let (mut shell, state) = shell();
        let mut model = adapter();
        model.fields[0].max_bytes = std::num::NonZeroUsize::new(2048).unwrap();
        let draft = kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: model.id.clone(),
            values: [("tenant".into(), format!("{}TAIL", "segment/".repeat(80)))].into(),
        };
        state.lock().unwrap().setup_adapters = vec![model];
        state.lock().unwrap().setup_edit = Some((draft, vec!["tenant".into()]));
        shell.configure.connections = vec![kyubi_context::mapping_workspace::WorkspaceConnection {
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
        kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: model.id,
            values: [("tenant".into(), "plant".into())].into(),
        },
        Vec::new(),
    ));
    shell.configure.connections = vec![kyubi_context::mapping_workspace::WorkspaceConnection {
        id: kyubi_core::DeviceId::new("business").unwrap(),
        description: "Business source".into(),
    }];
    shell.key(key(KeyCode::Char('E')));
    assert!(text(&mut shell, 80, 24).contains("Edit connection"));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Esc));
    assert!(text(&mut shell, 100, 28).contains("Discard entered settings?"));
    shell.key(key(KeyCode::Char('y')));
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
    assert!(!text(&mut shell, 100, 28).contains("Source endpoint"));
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
        vec![kyubi_adapter_contract::connection_setup::SetupAction {
            intent: None,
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
    shell.key(key(KeyCode::Esc));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 100, 28).contains("Test these exact settings"));
    assert!(!state.lock().unwrap().setup_confirmed);
}

#[test]
fn pending_preparation_retains_form_and_cannot_deliver_to_another_draft() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].actions =
        vec![kyubi_adapter_contract::connection_setup::SetupAction {
            intent: None,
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
    shell.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert!(matches!(shell.configure.screen, Screen::Setup(_)));
    assert!(text(&mut shell, 100, 28).contains("Inputs retained"));
    assert!(!state.lock().unwrap().setup_action_completed);
    shell.tick();
    assert!(state.lock().unwrap().setup_action_completed);
    shell.key(key(KeyCode::Esc)); // details -> preparation
    shell.key(key(KeyCode::Esc)); // preparation -> settings
    shell.key(key(KeyCode::Esc)); // settings -> chooser (retained)
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "x"
    );
}

#[test]
fn typed_defaults_choices_and_references_use_the_common_configure_form() {
    use kyubi_adapter_contract::connection_setup::{SetupOption, SetupValueKind};
    let (mut shell, state) = shell();
    let make = |id: &str, label: &str, kind, default: Option<&str>| SetupField {
        essential: None,
        draft: None,
        id: id.into(),
        label: label.into(),
        help: format!("Configure {label}"),
        required: true,
        max_bytes: std::num::NonZeroUsize::new(128).unwrap(),
        kind,
        default: default.map(str::to_owned),
        apply: None,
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
        .map(|index| SetupField { draft: None, essential: None,
            id: format!("setting_{index}"),
            label: format!("Setting {index}"),
            help: format!("Help for setting {index}. This explanation deliberately wraps across several rows so the keyboard actions must stay visible below the status panel."),
            required: true,
            max_bytes: std::num::NonZeroUsize::new(8).unwrap(),
            kind: Default::default(),
            default: Some("value".into()),
            apply: None,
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
        assert!(rendered.contains("Test Enter"));
        assert!(rendered.contains("Review Ctrl+R"));
        assert!(rendered.contains("[Esc] Keep editing"));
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
        assert!(rendered.contains("[y] Confirm"));
    }
}

#[test]
fn focused_source_settings_use_owner_fields_and_full_context_at_both_sizes() {
    for (width, height) in [(80, 24), (160, 50)] {
        let (mut shell, state) = shell();
        let model = adapter();
        state.lock().unwrap().source_edit =
            Some(kyubi_adapter_contract::connection_setup::SettingsEditor {
                adapter: model.clone(),
                draft: kyubi_adapter_contract::connection_setup::SetupDraft {
                    adapter: model.id,
                    values: [("tenant".into(), "plant".into())].into(),
                },
                context: kyubi_adapter_contract::connection_setup::SetupReport {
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

#[test]
fn back_resumes_each_adapter_draft_and_cancel_requires_explicit_discard() {
    let (mut shell, state) = shell();
    let mut other = adapter();
    other.id = "independent-erp".into();
    other.label = "ERP fixture".into();
    state.lock().unwrap().setup_adapters.push(other);
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for ch in "plant".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Esc));
    assert!(text(&mut shell, 80, 24).contains("Resume entered settings"));
    shell.key(key(KeyCode::Down));
    shell.key(key(KeyCode::Enter));
    for ch in "erp".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Esc));
    shell.key(key(KeyCode::Up));
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 80, 24).contains("plant"));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Test these exact settings"));
    shell.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Discard entered settings?"));
    shell.key(key(KeyCode::Esc));
    assert!(text(&mut shell, 80, 24).contains("plant"));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "plant"
    );
    shell.key(key(KeyCode::Esc));
    shell.key(key(KeyCode::Down));
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 80, 24).contains("erp"));
    shell.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert!(!state.lock().unwrap().setup_confirmed);
}

#[test]
fn basic_and_advanced_use_declared_defaults_and_preserve_custom_values() {
    use kyubi_adapter_contract::connection_setup::SetupValueKind;
    let (mut shell, state) = shell();
    let mut optional = adapter().fields.remove(0);
    optional.id = "optional".into();
    optional.label = "Optional root".into();
    optional.required = false;
    let mut timing = optional.clone();
    timing.id = "poll".into();
    timing.label = "Polling".into();
    timing.default = Some("25".into());
    timing.kind = SetupValueKind::Unsigned {
        min: 1,
        max: 100,
        unit: "ms".into(),
    };
    timing.max_bytes = std::num::NonZeroUsize::new(8).unwrap();
    state.lock().unwrap().setup_adapters[0]
        .fields
        .extend([optional, timing]);
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    let basic = text(&mut shell, 80, 24);
    assert!(basic.contains("Optional root"));
    assert!(!basic.contains("Polling (ms)"));
    assert!(basic.contains("Advanced 1 / 0 changed"));
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Tab));
    // Defaulted field is not silently part of basic Tab order.
    shell.key(key(KeyCode::Char('2')));
    shell.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Polling (ms)"));
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Tab));
    shell.key(key(KeyCode::Backspace));
    shell.key(key(KeyCode::Char('7')));
    shell.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Advanced 1 / 1 changed"));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    let draft = state.lock().unwrap().setup_tested.clone().unwrap();
    assert_eq!(draft.values["tenant"], "x2");
    assert_eq!(draft.values["poll"], "27");
    assert_eq!(draft.values["optional"], "");
    shell.key(key(KeyCode::Esc));
    shell.key(key(KeyCode::Enter));
    shell.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("27"));
}

fn click_text(shell: &mut Shell, label: &str) {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let screen = text(shell, 100, 28);
    let (row, column) = screen
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            line.find(label)
                .map(|byte| (row, line[..byte].chars().count()))
        })
        .unwrap_or_else(|| panic!("missing {label}: {screen}"));
    shell.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: column as u16,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    });
}

#[test]
fn visible_add_action_keyboard_and_mouse_route_to_the_same_guarded_workflow() {
    let (mut shell, state) = shell();
    assert!(text(&mut shell, 80, 24).contains("Add connection  Shift+A"));
    shell.key(key(KeyCode::BackTab));
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 80, 24).contains("Choose adapter"));
    shell.key(key(KeyCode::Esc));
    click_text(&mut shell, "Add connection  Shift+A");
    click_text(&mut shell, "Business fixture");
    shell.key(key(KeyCode::Char('x')));
    click_text(&mut shell, "Test Enter");
    shell.tick();
    click_text(&mut shell, "Review Ctrl+R");
    click_text(&mut shell, "[Esc] Keep editing");
    assert!(!state.lock().unwrap().setup_confirmed);
    click_text(&mut shell, "Cancel Ctrl+X");
    click_text(&mut shell, "Keep editing Esc");
    assert!(text(&mut shell, 100, 28).contains("x"));
    click_text(&mut shell, "Review Ctrl+R");
    click_text(&mut shell, "[y] Confirm");
    assert!(state.lock().unwrap().setup_confirmed);
}

#[test]
fn certificate_navigation_returns_one_level_and_never_erases_inputs() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].actions =
        vec![kyubi_adapter_contract::connection_setup::SetupAction {
            intent: None,
            id: "prepare".into(),
            label: "Prepare identity".into(),
        }];
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    for ch in "plant".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Esc)); // review -> preparation
    assert!(text(&mut shell, 80, 24).contains("Prepare security"));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('y')));
    shell.tick();
    assert!(text(&mut shell, 80, 24).contains("fixture/own/cert.der"));
    shell.key(key(KeyCode::Esc)); // details -> preparation
    shell.key(key(KeyCode::Esc)); // preparation -> settings
    assert!(text(&mut shell, 80, 24).contains("plant"));
    shell.key(key(KeyCode::Esc)); // settings -> picker
    shell.key(key(KeyCode::Enter));
    assert!(text(&mut shell, 80, 24).contains("plant"));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "plant"
    );
    assert!(!state.lock().unwrap().setup_confirmed);
}

#[test]
fn setup_remains_readable_in_monochrome_ascii_and_small_viewports() {
    for (no_color, utf8) in [(false, true), (true, true), (true, false)] {
        for (width, height) in [(80, 24), (160, 50), (35, 10)] {
            let state = Arc::new(Mutex::new(fake::State {
                setup_adapters: vec![adapter()],
                ..Default::default()
            }));
            let mut shell = Shell::new(
                Box::new(fake::Fake {
                    state,
                    initial: None,
                }),
                Theme::new(no_color, utf8),
            );
            shell.key(key(KeyCode::Char('A')));
            shell.key(key(KeyCode::Enter));
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
                .unwrap();
            let buffer = terminal.backend().buffer();
            let screen = kyubi_tui::render::plain_text(buffer);
            if height >= 24 {
                assert!(screen.contains("Tenant reference"));
                assert!(screen.contains("Test Enter"));
                assert!(screen.contains("[Esc] Keep editing"));
                assert!(screen.contains("Cancel Ctrl+X"));
                assert!(
                    buffer
                        .content
                        .iter()
                        .any(|cell| cell.modifier.contains(ratatui::style::Modifier::REVERSED))
                );
            }
            if no_color {
                assert!(
                    buffer
                        .content
                        .iter()
                        .all(|cell| cell.fg == ratatui::style::Color::Reset
                            && cell.bg == ratatui::style::Color::Reset)
                );
            }
            if !utf8 {
                assert!(screen.is_ascii(), "{screen}");
            }
        }
    }
}

#[test]
fn field_details_return_to_the_form_even_when_preparation_actions_exist() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].actions =
        vec![kyubi_adapter_contract::connection_setup::SetupAction {
            intent: None,
            id: "prepare".into(),
            label: "Prepare identity".into(),
        }];
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    shell.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Setting details"));
    shell.key(key(KeyCode::Esc));
    assert!(text(&mut shell, 80, 24).contains("Basic settings"));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "x2"
    );
}

#[test]
fn default_only_forms_cannot_collapse_every_field_and_edit_invisibly() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_adapters[0].fields[0].default = Some("plant".into());
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(text(&mut shell, 80, 24).contains("Tenant reference"));
    shell.key(key(KeyCode::Char('2')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    assert_eq!(
        state.lock().unwrap().setup_tested.as_ref().unwrap().values["tenant"],
        "plant2"
    );
}

#[test]
fn multiline_test_status_preserves_distinct_lines() {
    let (mut shell, state) = shell();
    state.lock().unwrap().setup_test_details = Some(vec![(
        "Timing".into(),
        "Publishing: 250 ms\nGap heartbeat: 7 s".into(),
    )]);
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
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
    }
}

#[test]
fn confirmed_connection_focus_and_enter_target_the_new_connection() {
    use kyubi_context::mapping_workspace::WorkspaceConnection;
    use kyubi_core::DeviceId;
    let (mut shell, state) = shell();
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('x')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    state.lock().unwrap().configured_connections = Some(vec![
        WorkspaceConnection {
            id: DeviceId::new("batch-plc").unwrap(),
            description: "Old fixture".into(),
        },
        WorkspaceConnection {
            id: DeviceId::new("new-fixture").unwrap(),
            description: "New fixture".into(),
        },
    ]);
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert_eq!(shell.configure.tree_cursor, 1);
    shell.key(key(KeyCode::Enter));
    assert_eq!(
        state
            .lock()
            .unwrap()
            .browsed_connection
            .as_ref()
            .unwrap()
            .as_str(),
        "new-fixture"
    );
}
