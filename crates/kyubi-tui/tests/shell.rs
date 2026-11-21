//! Persistent tabs cannot discard Configure edits or bypass its quit guard.
#![allow(clippy::unwrap_used)]
#[path = "support/workspace_fake.rs"]
mod fake;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_tui::{
    shell::{Shell, Tab},
    theme::Theme,
    workspace::Screen,
};
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn non_default_palette_reaches_configure_and_read_only_workspaces() {
    let text = include_str!("../../../config/tui.toml")
        .replace("[144, 188, 255]", "[11, 22, 33]")
        .replace("[239, 159, 193]", "[44, 55, 66]");
    let settings = kyubi_tui::theme::Settings::parse(&text).unwrap();
    let mut shell = Shell::with_settings(
        Box::new(fake::Fake {
            state: Default::default(),
            initial: Some(fake::draft()),
        }),
        Theme::new(false, true),
        settings,
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 50)).unwrap();
    terminal
        .draw(|f| shell.render(f, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    assert!(
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .any(|cell| cell.fg == ratatui::style::Color::Rgb(11, 22, 33))
    );
    shell.key(key(KeyCode::F(6)));
    terminal
        .draw(|f| shell.render(f, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    assert!(
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .any(|cell| cell.fg == ratatui::style::Color::Rgb(44, 55, 66))
    );
}

#[test]
fn business_connection_preview_reports_result_without_changing_the_review_draft() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.key(key(KeyCode::Char('B')));
    assert!(matches!(
        shell.configure.screen,
        Screen::BusinessPreview(kyubi_tui::workspace::BusinessPreviewState::Previewing)
    ));
    shell.tick();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(i64::default())))
        .unwrap();
    assert!(
        kyubi_tui::render::plain_text(terminal.backend().buffer()).contains("plant/maintenance")
    );
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert!(shell.configure.dirty);
}

#[test]
fn business_delivery_requires_explicit_confirmation_after_review() {
    let state = std::sync::Arc::new(std::sync::Mutex::new(fake::State::default()));
    let io = fake::Fake {
        state: state.clone(),
        initial: None,
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.key(key(KeyCode::Char('B')));
    shell.tick();
    shell.key(key(KeyCode::Char('y')));
    assert!(!state.lock().unwrap().business_delivery_started);
    shell.key(key(KeyCode::Char('d')));
    assert!(!state.lock().unwrap().business_delivery_started);
    shell.key(key(KeyCode::Char('y')));
    assert!(state.lock().unwrap().business_delivery_started);
    shell.tick();
    assert!(matches!(
        shell.configure.screen,
        Screen::BusinessPreview(kyubi_tui::workspace::BusinessPreviewState::Delivered(Ok(_)))
    ));
}

#[test]
fn first_connection_is_configured_only_after_review_confirmation() {
    let state = std::sync::Arc::new(std::sync::Mutex::new(fake::State::default()));
    let io = fake::Fake {
        state: state.clone(),
        initial: None,
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Char('p')));
    shell.key(key(KeyCode::Enter));
    shell.tick();
    shell.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(state.lock().unwrap().confirmed_connection.is_none());
    shell.key(key(KeyCode::Esc));
    assert!(state.lock().unwrap().confirmed_connection.is_none());
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert_eq!(
        state.lock().unwrap().confirmed_connection.as_deref(),
        Some("p")
    );
    assert!(matches!(shell.configure.screen, Screen::Review));
}

#[test]
fn connection_preview_displays_result_and_keeps_review_draft() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.key(key(KeyCode::Char('A')));
    shell.key(key(KeyCode::Char('p')));
    shell.key(key(KeyCode::Enter));
    assert!(matches!(
        shell.configure.screen,
        Screen::ConnectionPreview(_)
    ));
    shell.tick();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(i64::default())))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("Discovered fixture signals"));
    assert!(text.contains("Source endpoint") && text.contains("PKI trust directory"));
    shell.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(i64::default())))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("Saved inactive proposal"));
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert!(shell.configure.dirty);
}

#[test]
fn storage_panel_shows_paths_without_discarding_configure_edits() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.key(key(KeyCode::Char('S')));
    assert!(matches!(
        shell.configure.screen,
        Screen::Storage {
            paths: Some(_),
            check: None
        }
    ));
    shell.tick();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(i64::default())))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("Workspace storage"));
    assert!(text.contains("fixture/raw"));
    assert!(text.contains("fixture-fs (supported)"));
    assert!(text.contains("encryption are unverified"));
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert!(shell.configure.dirty);
}
#[test]
fn tabs_retain_edit_buffers_and_guard_global_quit() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.configure.screen = Screen::Search("pending text".into());
    shell.key(key(KeyCode::F(2)));
    assert_eq!(shell.tab, Tab::Operate);
    shell.key(key(KeyCode::F(1)));
    assert!(matches!(&shell.configure.screen,Screen::Search(s) if s=="pending text"));
    shell.key(key(KeyCode::F(2)));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(&shell.configure.screen,Screen::Search(s) if s=="pending text"));
    shell.configure.screen = Screen::Review;
    shell.key(key(KeyCode::F(2)));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(shell.configure.screen, Screen::Quit));
}
#[test]
fn inspect_search_accepts_q_without_bypassing_configure_guard() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.dirty = true;
    shell.key(key(KeyCode::F(3)));
    shell.key(key(KeyCode::Char('/')));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert_eq!(shell.tab, Tab::Inspect);
    shell.key(key(KeyCode::Esc));
    assert!(!shell.key(key(KeyCode::Char('q'))));
    assert!(matches!(shell.configure.screen, Screen::Quit));
}
#[test]
fn tab_bar_clears_the_underlying_header() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let line = kyubi_tui::render::plain_text(terminal.backend().buffer())
        .lines()
        .next()
        .unwrap()
        .to_owned();
    for key in 1..=6 {
        assert!(line.contains(&format!("F{key}")), "{line}");
    }
    assert!(line.contains("Kyubi"));
    assert!(line.contains("Waiting"));
    assert!(!line.contains("Metadata"));

    let settings = include_str!("../../../config/tui.toml").replace("Kyubi\"", "Workshop Kyubi\"");
    let settings = kyubi_tui::theme::Settings::parse(&settings).unwrap();
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::with_settings(Box::new(io), Theme::new(true, true), settings);
    let mut narrow = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    narrow
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let text = kyubi_tui::render::plain_text(narrow.backend().buffer());
    let header = text.lines().next().unwrap();
    assert!(
        header.contains("Workshop Kyubi") && header.contains("Waiting"),
        "{header}"
    );
    for key in 1..=6 {
        assert!(header.contains(&format!("F{key}")), "{header}");
    }
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let screen = kyubi_tui::render::plain_text(terminal.backend().buffer());
    let header = screen.lines().next().unwrap();
    assert!(header.contains("⠙⢶⡦⣤⣤⢴⡶⠋ Workshop Kyubi"));
    assert!(header.contains("F6 ◇ Ontology"));

    shell.configure.nerd_icons = true;
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let screen = kyubi_tui::render::plain_text(terminal.backend().buffer());
    let header = screen.lines().next().unwrap();
    assert!(header.contains("\u{f1b3} Model"));
    assert!(header.contains("\u{f0e8} Ontology"));

    shell.theme = Theme::new(true, false);
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let screen = kyubi_tui::render::plain_text(terminal.backend().buffer());
    let header = screen.lines().next().unwrap();
    assert!(header.is_ascii());
    assert!(header.contains("F6 Ontology"));
}

#[test]
fn model_class_link_returns_to_the_selected_equipment_and_preserves_configure() {
    let io = fake::Fake {
        state: Default::default(),
        initial: Some(fake::draft()),
    };
    let mut shell = Shell::new(Box::new(io), Theme::new(true, true));
    shell.configure.screen = Screen::Search("pending text".into());
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut screen = |shell: &mut Shell| {
        terminal
            .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
            .unwrap();
        kyubi_tui::render::plain_text(terminal.backend().buffer())
    };

    shell.key(key(KeyCode::F(5)));
    assert_eq!(shell.tab, Tab::Model);
    shell.key(key(KeyCode::Down));
    assert!(screen(&mut shell).contains("pressure | batch-plc | bar"));
    shell.key(key(KeyCode::Enter));
    assert_eq!(shell.tab, Tab::Ontology);
    assert!(screen(&mut shell).contains("Rules for vessel"));
    shell.key(key(KeyCode::F(2)));
    shell.key(key(KeyCode::F(6)));
    assert!(screen(&mut shell).contains("Esc back to equipment"));
    shell.key(key(KeyCode::Esc));
    assert_eq!(shell.tab, Tab::Model);
    assert!(screen(&mut shell).contains("pressure | batch-plc | bar"));
    shell.key(key(KeyCode::F(1)));
    assert!(matches!(&shell.configure.screen, Screen::Search(text) if text == "pending text"));
}

#[test]
fn business_groups_connections_and_keeps_the_latest_revision_per_record() {
    use kyubi_adapter_contract::inspect::*;
    use kyubi_core::{EdgeId, Hash32, Kind, LogId, RecordRef, SeqId};
    use kyubi_tui::inspect::{Job, Reply};
    let mut shell = Shell::new(
        Box::new(fake::Fake {
            state: Default::default(),
            initial: None,
        }),
        Theme::new(true, true),
    );
    shell.key(key(KeyCode::F(4)));
    let log = LogId::raw(EdgeId::new("demo").unwrap());
    let row =
        |seq, instance: &str, entity: &str, resource: &str, label: &str, status: &str| Evidence {
            reference: RecordRef {
                log: log.clone(),
                seq: SeqId::new(seq).unwrap(),
            },
            hash: Hash32::from_bytes([0; 32]),
            previous: Hash32::from_bytes([0; 32]),
            kind: Kind::of("BusinessObservation", 1).unwrap(),
            at: None,
            device: None,
            channel: None,
            command: None,
            business: Some(BusinessPreview {
                group: BusinessGroup {
                    scope: "demo".into(),
                    instance: instance.into(),
                    entity: entity.into(),
                },
                external_id: "123".into(),
                resource: resource.into(),
                label: label.into(),
                status: Some(status.into()),
                deleted: false,
            }),
            summary: label.into(),
            details: Vec::new(),
            links: Vec::new(),
        };
    let head = SeqId::new(4).ok();
    let (generation, _) = shell.business.take_work().unwrap();
    shell.business.receive(
        generation,
        Ok(Reply::Page(Page {
            log: log.clone(),
            records: vec![row(
                1,
                "cmms",
                "work-order",
                "Work orders",
                "WO-1",
                "Assignment",
            )],
            head,
            through: SeqId::new(1).ok(),
            more: true,
        })),
    );
    let (generation, Job::Page(next)) = shell.business.take_work().unwrap() else {
        panic!("expected the next evidence page");
    };
    assert_eq!(next.after, SeqId::new(1).ok());
    shell.business.receive(
        generation,
        Ok(Reply::Page(Page {
            log: log.clone(),
            records: vec![
                row(2, "crm", "case", "Cases", "Case 1", "Open"),
                row(3, "cmms", "work-order", "Work orders", "WO-1", "Execution"),
                row(4, "crm", "account", "Accounts", "Account 1", "Active"),
            ],
            head,
            through: head,
            more: false,
        })),
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("3 latest sealed records"));
    assert!(text.contains("Work orders (1)"));
    assert!(text.contains("Cases (1)"));
    assert!(text.contains("Accounts (1)"));
    assert_eq!(text.matches("demo/crm").count(), 1);
    assert!(text.contains("Execution"));
    assert!(!text.contains("Assignment"));
    shell.key(key(KeyCode::Enter));
    let (_, Job::Page(evidence)) = shell.business.take_work().unwrap() else {
        panic!("expected an exact evidence request");
    };
    assert_eq!(evidence.expected, Some(log));
    assert_eq!(evidence.after, SeqId::new(2).ok());
}

#[test]
fn settings_completion_is_polled_without_discovery_and_while_another_tab_is_visible() {
    use kyubi_adapter_contract::configuration::{SettingField, SettingsView};
    let state = std::sync::Arc::new(std::sync::Mutex::new(fake::State::default()));
    let mut shell = Shell::new(
        Box::new(fake::Fake {
            state: state.clone(),
            initial: None,
        }),
        Theme::new(true, true),
    );
    shell.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    assert!(!shell.configure.busy);
    shell.key(key(KeyCode::F(2)));
    state.lock().unwrap().settings_result = Some(Ok(SettingsView {
        revision: "11".repeat(32).parse().unwrap(),
        fields: vec![SettingField {
            name: "ui.freshness_ms".into(),
            value: 750,
            zero_allowed: false,
        }],
    }));
    assert!(shell.tick());
    shell.key(key(KeyCode::F(1)));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|f| shell.render(f, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("ui.freshness ms"));
    assert!(text.contains("Desired settings loaded"));
    assert!(!text.contains("Loading settings"));
    shell.key(key(KeyCode::Esc));
    assert!(matches!(shell.configure.screen, Screen::Review));
}

#[test]
fn searchable_help_preserves_tab_focus_and_draft() {
    let mut shell = Shell::new(
        Box::new(fake::Fake {
            state: Default::default(),
            initial: Some(fake::draft()),
        }),
        Theme::new(false, true),
    );
    shell.configure.dirty = true;
    shell.key(key(KeyCode::Char('?')));
    for ch in "appearance".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|f| shell.render(f, kyubi_core::TimestampMs::new(0)))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("Context help"));
    // The signals context has no appearance action: show a clear empty result.
    assert!(text.contains("No matching actions") || text.contains("including appearance"));
    shell.key(key(KeyCode::Esc));
    assert!(shell.configure.dirty);
    assert_eq!(shell.tab, Tab::Configure);
    assert!(matches!(shell.configure.screen, Screen::Review));
}
