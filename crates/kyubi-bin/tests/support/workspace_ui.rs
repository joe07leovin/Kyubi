//! The actual connection-workspace adapter, without Docker or an OPC UA server.
use super::*;
use kyubi_connectors::opcua::{BrowseReport, BrowsedVariable, LimitReached, ValueRank};
use kyubi_core::mapping_workspace::{RowField, SharedField};
use kyubi_core::{ActorId, PayloadEncoding};
#[path = "../../../kyubi-connectors/tests/support/certs.rs"]
#[allow(dead_code)]
mod certificate_fixture;

#[test]
fn appearance_normal_shell_settings_flow_saves_file_and_preserves_collector_configuration() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let owners = backend.component_settings().unwrap();
    let owner_index = owners
        .iter()
        .position(|owner| owner.id == kyubi_config::appearance::OWNER)
        .unwrap();
    let editor = backend
        .edit_component_settings(&owners[owner_index].id)
        .unwrap();
    let field_index = editor
        .adapter
        .fields
        .iter()
        .position(|field| field.id == "wordmark")
        .unwrap();
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    shell.key(key(KeyCode::Char('P')));
    for _ in 0..owner_index {
        shell.key(key(KeyCode::Down));
    }
    shell.key(key(KeyCode::Enter));
    for _ in 0..field_index {
        shell.key(key(KeyCode::Tab));
    }
    for _ in editor.draft.values["wordmark"].chars() {
        shell.key(key(KeyCode::Backspace));
    }
    for ch in "Plant console".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Enter));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        shell.tick();
        if matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.ready_for_review())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "appearance check did not complete"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(
        matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.reviewing())
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| shell.render(frame, crate::log_view::now()))
        .unwrap();
    let text = kyubi_tui::render::plain_text(terminal.backend().buffer());
    assert!(text.contains("Plant console"));
    assert!(text.contains("[y] Confirm"));
    shell.key(key(KeyCode::Esc));
    assert!(!config.with_file_name("tui.toml").exists());
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
    drop(shell);
    assert_eq!(std::fs::read(&config).unwrap(), original);
    let saved = std::fs::read_to_string(config.with_file_name("tui.toml")).unwrap();
    assert_eq!(
        kyubi_config::appearance::parse(&saved).unwrap().wordmark,
        "Plant console"
    );
    let settings = kyubi_tui::theme::Settings::parse(&saved).unwrap();
    let reopened = Backend::new(&config, None).unwrap();
    let mut shell = kyubi_tui::shell::Shell::with_settings(
        Box::new(reopened),
        kyubi_tui::theme::Theme::new(false, true),
        settings,
    );
    terminal
        .draw(|frame| shell.render(frame, crate::log_view::now()))
        .unwrap();
    assert!(kyubi_tui::render::plain_text(terminal.backend().buffer()).contains("Plant console"));
}

#[test]
fn business_preview_configuration_errors_do_not_expose_submitted_values() {
    let (_dir, config) = fixture();
    let marker = "private-input-regression-marker";
    std::fs::write(
        config.with_file_name("business-preview.toml"),
        format!("python = [\"{marker}\"]\n"),
    )
    .unwrap();
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use kyubi_tui::workspace::{BusinessPreviewState, Screen};
    let backend = Backend::new(&config, None).unwrap();
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    shell.key(KeyEvent::new(KeyCode::Char('B'), KeyModifiers::NONE));
    assert!(matches!(
        &shell.configure.screen,
        Screen::BusinessPreview(BusinessPreviewState::Previewing)
    ));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let error = loop {
        shell.tick();
        if let Screen::BusinessPreview(BusinessPreviewState::Previewed(Err(error))) =
            &shell.configure.screen
        {
            break error.clone();
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!error.contains(marker), "{error}");
    assert!(!error.contains("python ="), "{error}");
    assert!(error.contains("line"), "{error}");
    shell.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(matches!(&shell.configure.screen, Screen::Review));
}

#[test]
fn business_preview_uses_existing_input_budget_and_refuses_corrupt_policy() {
    use kyubi_core::configuration::ConfigurationRepository;
    for case in ["oversized", "utf8", "nonregular", "corrupt-policy"] {
        let (_dir, config) = fixture();
        let initial = Backend::new(&config, None).unwrap();
        drop(initial);
        let mut db = kyubi_config::Database::open(
            &crate::settings::path(&config),
            crate::settings::bootstrap(),
            crate::log_view::now(),
        )
        .unwrap();
        let current = db.snapshot().unwrap();
        let mut policy = current.policy;
        policy.runtime.runtime_input_max_bytes = std::num::NonZeroUsize::new(1024).unwrap();
        db.update(
            current.revision,
            policy,
            ActorId::new("input-test").unwrap(),
            crate::log_view::now(),
        )
        .unwrap();
        drop(db);
        let mut backend = Backend::new(&config, None).unwrap();
        let path = config.with_file_name("business-preview.toml");
        match case {
            "oversized" => std::fs::write(&path, vec![b'x'; 2048]).unwrap(),
            "utf8" => std::fs::write(&path, [0xff]).unwrap(),
            "nonregular" => std::fs::create_dir(&path).unwrap(),
            "corrupt-policy" => {
                std::fs::write(&path, "python='not-launched'\n").unwrap();
                std::fs::write(crate::settings::path(&config), b"invalid database fixture")
                    .unwrap();
            }
            _ => unreachable!(),
        }
        backend.start_business_preview().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let error = loop {
            if let Some(result) = backend.poll_business_preview() {
                break result.err().unwrap();
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(!error.contains("Cannot launch"), "{case}: {error}");
        assert!(backend.review_business_delivery().is_err());
        match case {
            "oversized" => assert!(error.contains("byte budget"), "{error}"),
            "utf8" => assert!(error.contains("UTF-8"), "{error}"),
            "nonregular" => assert!(error.contains("Cannot read"), "{error}"),
            "corrupt-policy" => assert!(!error.contains("not-launched"), "{error}"),
            _ => unreachable!(),
        }
    }
}

#[test]
fn live_native_sdk_policy_uses_f1_review_reopens_and_collects_sealed_evidence() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let Some(config) = std::env::var_os("KYUBI_TEST_SDK_SETTINGS_CONFIG") else {
        return;
    };
    let config = PathBuf::from(config);
    let bytes = std::fs::read(&config).unwrap();
    let active = load(&config).unwrap();
    let edge = active.edge_id(None).unwrap();
    assert_eq!(
        edge.as_str(),
        "sdk-settings-check",
        "disposable fixture only"
    );
    let original = active.opcua.devices[0].clone();
    let mut backend = Backend::new(&config, Some("sdk-settings-proof".into())).unwrap();
    let schema = backend.setup_adapters().unwrap().remove(0);
    let (opening, _) = backend.edit_connection_settings(&original.id).unwrap();
    let expected = kyubi_connectors::opcua::SdkLimits {
        max_array_length: 777,
        max_string_length: 32768,
        max_byte_string_length: 49152,
        max_chunk_count: 8,
        max_chunk_size: 16384,
        max_incoming_chunk_size: 24576,
        max_message_size: 131072,
        channel_lifetime_ms: 120000,
        session_lease_ms: 45000,
        request_timeout_ms: 9000,
        publish_timeout_ms: 11000,
        min_publish_interval_ms: 37,
        ..Default::default()
    };
    let requested = expected.values().unwrap();
    assert_ne!(
        original.sdk_policy(),
        expected,
        "reset this owned fixture before repeating"
    );
    let mut edits = requested
        .iter()
        .map(|(name, value)| {
            (
                schema
                    .fields
                    .iter()
                    .position(|field| &field.id == name)
                    .unwrap(),
                name,
                value,
            )
        })
        .collect::<Vec<_>>();
    edits.sort_by_key(|edit| edit.0);
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    shell.key(key(KeyCode::Char('E')));
    let mut selected = 0;
    for (index, name, value) in &edits {
        while selected < *index {
            shell.key(key(KeyCode::Tab));
            selected += 1;
        }
        for _ in opening.values[*name].chars() {
            shell.key(key(KeyCode::Backspace));
        }
        for ch in value.chars() {
            shell.key(key(KeyCode::Char(ch)));
        }
    }
    shell.key(key(KeyCode::Enter));
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    loop {
        shell.tick();
        if matches!(&shell.configure.screen,kyubi_tui::workspace::Screen::Setup(form) if form.ready_for_review())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "SDK settings test did not pass"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(
        matches!(&shell.configure.screen,kyubi_tui::workspace::Screen::Setup(form) if form.reviewing())
    );
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
    drop(shell);
    let active = load(&config).unwrap();
    let device = active.opcua.devices[0].clone();
    assert_eq!(device.sdk, Some(expected));
    assert_eq!(device.read_limits, original.read_limits);
    assert_eq!(device.history, original.history);
    assert_eq!(device.security, original.security);
    assert_eq!(device.identity, original.identity);
    assert_eq!(device.channels.len(), original.channels.len());
    assert_eq!(std::fs::read(&config).unwrap(), bytes);
    let reopened = Backend::new(&config, None)
        .unwrap()
        .edit_connection_settings(&device.id)
        .unwrap()
        .0;
    for (key, value) in requested {
        assert_eq!(reopened.values[&key], value);
    }
    collect_settings_device(device, edge);
}

#[test]
fn component_settings_preserve_the_supported_legacy_store_location() {
    let (_dir, config) = fixture();
    let legacy = config.with_file_name("mapping.csv");
    std::fs::write(&legacy, kyubi_mapping_csv::write_mapping(&[]).unwrap()).unwrap();
    assert_eq!(crate::state::store(&config), legacy);
    let (editing, editor) = component_edit(&config, "kyubi-mqtt-native").unwrap();
    let mut draft = editor.draft;
    draft.values.insert("poll_ms".into(), "79".into());
    let (candidate, _, _) =
        prepare_settings_candidate(&config, &editing, &draft, retained_connection_guard).unwrap();
    let digest = candidate.digest.clone();
    commit_connection_change(&config, candidate, &digest, Some("legacy-settings-test")).unwrap();
    assert_eq!(crate::state::store(&config), legacy);
    assert!(
        !crate::state::dir(&config)
            .join(crate::state::STORE)
            .exists()
    );
    assert_eq!(
        component_edit(&config, "kyubi-mqtt-native")
            .unwrap()
            .1
            .draft
            .values["poll_ms"],
        "79"
    );
}

#[test]
fn component_policy_uses_normal_f1_form_and_reopens_without_changing_base_or_selection() {
    check_component_f1_field("kyubi-mqtt-native", "poll_ms", "73");
}
#[test]
fn history_rebuild_batch_uses_normal_f1_form_and_reopens() {
    check_component_f1_field("kyubi-mqtt-native", "view_rebuild_records", "2");
}
fn check_component_f1_field(owner_id: &str, field_id: &str, value: &str) {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (_dir, config) = fixture();
    let base = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, Some("component-check".into())).unwrap();
    let mut original = discover_fixture(&config, &mut backend, None, &report());
    let key = SignalKey::of(&original.catalog()[0]);
    original.answer_row(&key, MappingStatus::Confirmed).unwrap();
    backend.apply(&original).unwrap();
    let store = crate::state::store(&config);
    let mapping = std::fs::read(mapping_bundle::current(&store).unwrap().mapping).unwrap();
    let owners = backend.component_settings().unwrap();
    let owner_index = owners
        .iter()
        .position(|owner| owner.id == owner_id)
        .unwrap();
    let owner = owners[owner_index].clone();
    let editor = backend.edit_component_settings(&owner.id).unwrap();
    let index = owner
        .fields
        .iter()
        .position(|field| field.id == field_id)
        .unwrap();
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    shell.key(key(KeyCode::Char('P')));
    for _ in 0..owner_index {
        shell.key(key(KeyCode::Down));
    }
    shell.key(key(KeyCode::Enter));
    for _ in 0..index {
        shell.key(key(KeyCode::Tab));
    }
    for _ in editor.draft.values[field_id].chars() {
        shell.key(key(KeyCode::Backspace));
    }
    for ch in value.chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    // Back to the owner chooser and resume the edited candidate before checking.
    shell.key(key(KeyCode::Esc));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Enter));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        shell.tick();
        if matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.ready_for_review())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "component test did not become ready"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(
        matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.reviewing())
    );
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
    drop(shell);
    let mut reopened = Backend::new(&config, None).unwrap();
    let editor = reopened.edit_component_settings(&owner.id).unwrap();
    assert_eq!(editor.draft.values[field_id], value);
    let requested = capture(&config, &store).unwrap();
    assert_eq!(requested.component_settings.len(), 1);
    assert_eq!(std::fs::read(&config).unwrap(), base);
    assert_eq!(
        std::fs::read(mapping_bundle::current(&store).unwrap().mapping).unwrap(),
        mapping
    );
    assert_eq!(load(&config).unwrap().opcua.devices[0].channels.len(), 1);
}

#[test]
fn live_existing_settings_use_the_normal_tui_then_collect_and_seal() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let Some(config) = std::env::var_os("KYUBI_TEST_EXISTING_SETTINGS_CONFIG") else {
        return;
    };
    let config = PathBuf::from(config);
    let before = std::fs::read(&config).unwrap();
    let active = load(&config).unwrap();
    let edge = active.edge_id(None).unwrap();
    assert_eq!(
        edge.as_str(),
        "existing-settings-check",
        "disposable fixture only"
    );
    let original = active.opcua.devices[0].clone();
    let next = if original.read_limits.source_output_capacity.get() == 3 {
        "4"
    } else {
        "3"
    };
    let mut backend = Backend::new(&config, Some("live-settings-test".into())).unwrap();
    let schema = backend.setup_adapters().unwrap().remove(0);
    let (opening, _) = backend.edit_connection_settings(&original.id).unwrap();
    let mut edits = vec![("source_output_capacity", next)];
    edits.extend([
        ("certificate_check_interval_ms", "200"),
        ("certificate_warning_days", "7"),
        ("subscription_keep_alive_count", "3"),
        ("channel_queue_cap", "41"),
        ("browse_references_per_node", "13"),
        ("browse_nodes_per_request", "2"),
        ("browse_supertype_depth", "2"),
        ("history_retry_count", "2"),
        ("session_probe_divisor", "4"),
        ("minimum_dead_session_ms", "500"),
        ("minimum_probe_interval_ms", "100"),
        ("browse_exclude_namespace_zero", "true"),
        ("mapping_exclude_namespace_zero", "false"),
        ("stall_publish_margin", "2"),
        ("stall_windows_before_resubscribe", "3"),
    ]);
    let mut edits: Vec<_> = edits
        .into_iter()
        .map(|(key, value)| {
            (
                schema
                    .fields
                    .iter()
                    .position(|field| field.id == key)
                    .unwrap(),
                key,
                value,
            )
        })
        .collect();
    edits.sort_by_key(|edit| edit.0);
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    shell.key(key(KeyCode::Char('E')));
    let mut selected = 0;
    for (index, name, value) in &edits {
        while selected < *index {
            shell.key(key(KeyCode::Tab));
            selected += 1;
        }
        for _ in opening.values[*name].chars() {
            shell.key(key(KeyCode::Backspace));
        }
        for ch in value.chars() {
            shell.key(key(KeyCode::Char(ch)));
        }
    }
    shell.key(key(KeyCode::Enter));
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    loop {
        shell.tick();
        if matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.ready_for_review())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "live settings test did not pass"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(
        matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.reviewing())
    );
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
    drop(shell);
    let active = load(&config).unwrap();
    let device = active.opcua.devices[0].clone();
    assert_eq!(device.read_limits.source_output_capacity.to_string(), next);
    let reopened = Backend::new(&config, Some("verify-settings".into()))
        .unwrap()
        .edit_connection_settings(&device.id)
        .unwrap()
        .0;
    for (_, name, value) in &edits {
        assert_eq!(&reopened.values[*name], value, "reopened {name}");
    }
    assert_eq!(device.security, original.security);
    assert_eq!(device.identity, original.identity);
    assert_eq!(device.channels.len(), original.channels.len());
    for (before, after) in original.channels.iter().zip(&device.channels) {
        assert_eq!(
            after.source_channel(&device.id),
            before.source_channel(&original.id)
        );
        assert_eq!(after.sampling_interval, before.sampling_interval);
        assert_eq!(after.queue_size_origin, before.queue_size_origin);
        if after.queue_size_origin == kyubi_connectors::opcua::QueueSizeOrigin::Configured {
            assert_eq!(after.queue_size, before.queue_size);
        } else {
            assert!(after.queue_size.get() <= device.read_limits.channel_queue_cap.get());
        }
    }
    assert_eq!(std::fs::read(&config).unwrap(), before);
    collect_settings_device(device, edge);
}

#[test]
fn live_existing_file_settings_collect_and_seal_without_changing_the_configuration() {
    let Some(config) = std::env::var_os("KYUBI_TEST_EXISTING_FILE_CONFIG") else {
        return;
    };
    let config = PathBuf::from(config);
    let before = std::fs::read(&config).unwrap();
    let active = load(&config).unwrap();
    let edge = active.edge_id(None).unwrap();
    assert_eq!(
        edge.as_str(),
        "existing-settings-check",
        "disposable fixture only"
    );
    let device = active.opcua.devices[0].clone();
    assert_eq!(device.read_limits.source_output_capacity.get(), 5);
    collect_settings_device(device, edge);
    assert_eq!(std::fs::read(&config).unwrap(), before);
}

fn collect_settings_device(device: kyubi_connectors::opcua::OpcUaDevice, edge: kyubi_core::EdgeId) {
    use kyubi_core::{LogStore as _, Source as _};
    let dir = tempfile::tempdir().unwrap();
    let wal_dir = dir.path().join("wal");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut source = kyubi_connectors::opcua::OpcUaSource::new(
            device,
            edge.clone(),
            kyubi_core::RunId::new(1),
            Arc::new(kyubi_connectors::SystemClock::new()),
            Arc::new(crate::log_view::NoAlarms),
        );
        source.connect().await.unwrap();
        let stop = CancellationToken::new();
        let mut stream = source.run(Box::pin(stop.clone().cancelled_owned()));
        let reading = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let event = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx))
                    .await
                    .unwrap()
                    .unwrap();
                if matches!(event, kyubi_core::SourceEvent::Reading(_)) {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        stop.cancel();
        tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(event) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                event.unwrap();
            }
        })
        .await
        .unwrap();
        drop(stream);
        let config = kyubi_wal::WalConfig::builder(
            &wal_dir,
            kyubi_core::LogId::raw(edge),
            kyubi_wal::LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .build()
        .unwrap();
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config)
            .await
            .unwrap();
        writer
            .append(vec![kyubi_core::Record::from(reading)])
            .await
            .unwrap();
        writer.close().await.unwrap();
    });
    let mut evidence = Vec::new();
    crate::log_view::verify_to(&wal_dir, &mut evidence).unwrap();
    println!("{}", String::from_utf8_lossy(&evidence));
}

#[test]
fn existing_connection_settings_preserve_identity_collection_and_reopen_values() {
    // Persistence/policy proof only; the live test supplies actual test evidence.
    let (_dir, config) = fixture();
    let config_before = std::fs::read(&config).unwrap();
    let active_before = load_for_edit(&config).unwrap();
    let mut backend = Backend::new(&config, Some("settings-test".into())).unwrap();
    let collection_before = backend.collection.clone();
    let (mut draft, fixed) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    assert_eq!(fixed, ["id", "endpoint", "trust_directory"]);
    draft
        .values
        .insert("source_output_capacity".into(), "3".into());
    draft
        .values
        .insert("history_chunk_values".into(), "17".into());
    assert!(backend.review_setup(&draft).is_err());
    backend.editing_settings.as_mut().unwrap().tested = Some(draft.clone());
    let review = backend.review_setup(&draft).unwrap();
    assert!(
        review
            .report
            .details
            .iter()
            .any(|(_, value)| value.contains("256 → 3"))
    );
    let (candidate, _, _) =
        settings_candidate(&config, backend.editing_settings.as_ref().unwrap(), &draft).unwrap();
    let candidate_collection = decode(&candidate.collection).unwrap();
    let details =
        settings_change_details(&config, &collection_before, &candidate_collection).unwrap();
    assert!(
        details
            .iter()
            .any(|(_, detail)| detail.contains("Source output queue: 256 → 3 entries"))
    );
    let mut forged = draft.clone();
    forged
        .values
        .insert("endpoint".into(), "opc.tcp://127.0.0.1:10".into());
    assert!(
        settings_candidate(&config, backend.editing_settings.as_ref().unwrap(), &forged).is_err()
    );
    assert!(backend.confirm_setup(&draft, "wrong-review").is_err());
    backend.confirm_setup(&draft, &review.digest).unwrap();
    let active = load(&config).unwrap();
    assert_eq!(
        active.opcua.devices[0]
            .read_limits
            .source_output_capacity
            .get(),
        3
    );
    assert_eq!(active.opcua.devices[0].history.chunk_values.get(), 17);
    assert_eq!(
        active.opcua.devices[0].security,
        active_before.opcua.devices[0].security
    );
    assert_eq!(
        active.opcua.devices[0].identity,
        active_before.opcua.devices[0].identity
    );
    assert_eq!(
        active.opcua.devices[0].channels,
        active_before.opcua.devices[0].channels
    );
    assert_eq!(
        serde_json::to_vec(&backend.collection.devices).unwrap(),
        serde_json::to_vec(&collection_before.devices).unwrap()
    );
    assert_eq!(std::fs::read(&config).unwrap(), config_before);
    drop(backend);
    let mut reopened = Backend::new(&config, None).unwrap();
    let (again, _) = reopened
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    assert_eq!(again.values["source_output_capacity"], "3");
    assert_eq!(again.values["history_chunk_values"], "17");
    assert_eq!(again.values["endpoint"], draft.values["endpoint"]);
    assert!(reopened.review_setup(&again).is_err());
}

#[test]
fn existing_connection_settings_reject_stale_base_and_invalid_or_failed_tests() {
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let (mut draft, _) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    draft
        .values
        .insert("source_output_capacity".into(), "0".into());
    assert!(backend.start_setup_test(&draft).is_err());
    draft
        .values
        .insert("source_output_capacity".into(), "3".into());
    backend.start_setup_test(&draft).unwrap();
    let started = std::time::Instant::now();
    loop {
        if let Some(result) = backend.poll_setup_test() {
            assert!(result.is_err());
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(backend.review_setup(&draft).is_err());
    assert_eq!(std::fs::read(&config).unwrap(), original);
    backend.editing_settings.as_mut().unwrap().tested = Some(draft.clone());
    let review = backend.review_setup(&draft).unwrap();
    let mut changed = original.clone();
    changed.extend_from_slice(b"\n# concurrent configuration edit\n");
    std::fs::write(&config, &changed).unwrap();
    assert!(backend.confirm_setup(&draft, &review.digest).is_err());
    assert_eq!(std::fs::read(&config).unwrap(), changed);
    assert!(
        mapping_bundle::read_collection(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
}

#[test]
fn settings_edits_never_follow_a_changed_or_invalid_workspace_location() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let (mut draft, _) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    draft
        .values
        .insert("source_output_capacity".into(), "3".into());
    let mut document: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    let other = dir.path().join("other-state");
    document["edge"]["state_dir"] = other.display().to_string().into();
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    assert!(
        backend
            .start_setup_test(&draft)
            .unwrap_err()
            .contains("Workspace location changed")
    );
    assert!(!other.exists());
    std::fs::write(&config, "[edge]\nid = [\"private-location-marker\"]").unwrap();
    let error = backend.start_setup_test(&draft).unwrap_err();
    assert!(!error.contains("private-location-marker"));
    assert!(!other.exists());
}

#[test]
fn settings_edit_rebases_only_an_already_applied_mapping_draft() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("settings-test".into())).unwrap();
    let mut original = discover_fixture(&config, &mut backend, None, &report());
    let key = SignalKey::of(&original.catalog()[0]);
    original.answer_row(&key, MappingStatus::Confirmed).unwrap();
    backend.apply(&original).unwrap();
    let mapping = std::fs::read(
        mapping_bundle::current(&crate::state::store(&config))
            .unwrap()
            .mapping,
    )
    .unwrap();
    let (mut draft, _) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    draft
        .values
        .insert("source_output_capacity".into(), "3".into());
    backend.editing_settings.as_mut().unwrap().tested = Some(draft.clone());
    let review = backend.review_setup(&draft).unwrap();
    backend.confirm_setup(&draft, &review.digest).unwrap();
    assert_eq!(
        std::fs::read(
            mapping_bundle::current(&crate::state::store(&config))
                .unwrap()
                .mapping
        )
        .unwrap(),
        mapping
    );
    let restored = backend.resume().unwrap().unwrap();
    assert!(restored.saved);
    let mut source_editor = backend.edit_source_settings(&key).unwrap();
    source_editor
        .draft
        .values
        .insert("queue_size".into(), "17".into());
    backend.editing_settings.as_mut().unwrap().tested = Some(source_editor.draft.clone());
    let review = backend.review_setup(&source_editor.draft).unwrap();
    backend
        .confirm_setup(&source_editor.draft, &review.digest)
        .unwrap();
    let source_restored = backend.resume().unwrap().unwrap();
    assert!(source_restored.saved);
    assert_eq!(
        source_restored.workspace.catalog(),
        restored.workspace.catalog()
    );
    assert_eq!(
        std::fs::read(
            mapping_bundle::current(&crate::state::store(&config))
                .unwrap()
                .mapping
        )
        .unwrap(),
        mapping
    );
    let mut dirty = source_restored.workspace;
    dirty.answer_row(&key, MappingStatus::Ignore).unwrap();
    backend.save(&dirty).unwrap();
    let (mut next, _) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    next.values
        .insert("source_output_capacity".into(), "4".into());
    assert!(backend.start_setup_test(&next).is_err());
}

#[test]
fn reviewed_settings_extension_rejects_bad_targets_missing_groups_and_invalid_values() {
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let (mut draft, _) = backend
        .edit_connection_settings(&DeviceId::new("plc").unwrap())
        .unwrap();
    draft
        .values
        .insert("source_output_capacity".into(), "3".into());
    let (candidate, _, _) =
        settings_candidate(&config, backend.editing_settings.as_ref().unwrap(), &draft).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&candidate.collection).unwrap();
    for failure in 0..4 {
        let mut invalid = value.clone();
        match failure {
            0 => {
                invalid["opcua_settings"][0]["id"] = "missing-connection".into();
            }
            1 => {
                let duplicate = invalid["opcua_settings"][0].clone();
                invalid["opcua_settings"]
                    .as_array_mut()
                    .unwrap()
                    .push(duplicate);
            }
            2 => {
                invalid["opcua_settings"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("browse");
            }
            _ => {
                invalid["opcua_settings"][0]["tuning"]["read_limits"]["source_output_capacity"] =
                    0.into();
            }
        }
        assert!(validate_collection(&config, &serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    assert_eq!(std::fs::read(&config).unwrap(), original);
    assert!(
        mapping_bundle::read_collection(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
}

#[test]
fn existing_settings_file_review_binds_exact_bytes_and_preserves_the_prior_revision() {
    for case in ["connection", "resource", "sdk"] {
        let resource = case == "resource";
        let (dir, config) = fixture();
        let mut backend = Backend::new(&config, None).unwrap();
        let mut draft = if resource {
            backend
                .edit_source_settings(&SignalKey {
                    device: DeviceId::new("plc").unwrap(),
                    address: ChannelAddress::new("nsu=urn:line;s=A").unwrap(),
                })
                .unwrap()
                .draft
        } else {
            backend
                .edit_connection_settings(&DeviceId::new("plc").unwrap())
                .unwrap()
                .0
        };
        draft.values.insert(
            if resource {
                "queue_size"
            } else {
                "source_output_capacity"
            }
            .into(),
            if resource { "17" } else { "3" }.into(),
        );
        if case == "sdk" {
            draft
                .values
                .insert("sdk_request_timeout_ms".into(), "9000".into());
        }
        let (candidate, active, _) =
            settings_candidate(&config, backend.editing_settings.as_ref().unwrap(), &draft)
                .unwrap();
        let collection = dir.path().join("settings.json");
        // mapping.csv beside channels.toml is the legacy active-store location.
        let mapping = dir.path().join("settings-candidate.csv");
        std::fs::write(&collection, &candidate.collection).unwrap();
        let row = RawMappingRow {
            row: 2,
            device: "plc".into(),
            address: "nsu=urn:line;s=A".into(),
            status: "suggested".into(),
            ..Default::default()
        };
        let bytes = kyubi_mapping_csv::write_mapping_with_metadata(
            &MappingSchema::current().for_standards(&active.standards),
            &[row],
            Some(&ExportMetadata {
                base_digest: candidate.mapping_base.clone(),
                captured_at: "2026-11-07 10:00 UTC".into(),
            }),
        )
        .unwrap();
        std::fs::write(&mapping, &bytes).unwrap();
        let mut args = crate::cli::WorkspaceApplyArgs {
            mapping,
            collection: collection.clone(),
            collection_base: candidate.collection_base.clone(),
            settings_review: None,
            yes: true,
            by: Some("file-settings-test".into()),
        };
        let error = apply(&config, &args).unwrap_err();
        assert!(
            format!("{error:#}").contains("--settings-review"),
            "{error:#}"
        );
        let digest =
            settings_review_digest(&args.collection_base, &candidate.collection, &bytes).unwrap();
        args.settings_review = Some(digest);
        let mut changed = candidate.collection.clone();
        changed.push(b'\n');
        std::fs::write(&collection, changed).unwrap();
        assert!(apply(&config, &args).is_err());
        assert!(
            mapping_bundle::read_collection(&crate::state::store(&config))
                .unwrap()
                .is_none()
        );
        std::fs::write(&collection, &candidate.collection).unwrap();
        apply(&config, &args).unwrap();
        let active = load(&config).unwrap();
        if resource {
            assert_eq!(active.opcua.devices[0].channels[0].queue_size.get(), 17);
        } else if case == "sdk" {
            assert_eq!(
                active.opcua.devices[0].sdk.unwrap().request_timeout_ms,
                9000
            );
        } else {
            assert_eq!(
                active.opcua.devices[0]
                    .read_limits
                    .source_output_capacity
                    .get(),
                3
            );
        }
    }
}
#[test]
fn supervision_settings_use_the_common_worker_review_and_reopen() {
    use kyubi_core::configuration::{SettingsEdit, SettingsView};
    fn poll(backend: &mut Backend) -> SettingsView {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(view) = backend.poll_settings() {
                return view.unwrap();
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, Some("supervision-editor".into())).unwrap();
    backend.start_settings(None).unwrap();
    let mut view = poll(&mut backend);
    let opening = view.revision;
    for (name, value) in [
        ("supervision.control_queue", 2),
        ("supervision.readiness_poll_ms", 7),
        ("supervision.reap_interval_ms", 13),
    ] {
        assert!(
            view.fields
                .iter()
                .any(|field| field.name == name && !field.zero_allowed)
        );
        backend
            .start_settings(Some(SettingsEdit {
                expected: view.revision,
                name: name.into(),
                value,
            }))
            .unwrap();
        view = poll(&mut backend);
        assert_eq!(
            view.fields
                .iter()
                .find(|field| field.name == name)
                .unwrap()
                .value,
            value
        );
    }
    backend
        .start_settings(Some(SettingsEdit {
            expected: opening,
            name: "supervision.control_queue".into(),
            value: 3,
        }))
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = backend.poll_settings() {
            assert!(result.is_err());
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(backend);
    let snapshot = crate::settings::load(&config).unwrap();
    assert_eq!(snapshot.policy.supervision.control_queue.get(), 2);
    assert_eq!(snapshot.policy.supervision.readiness_poll_ms.get(), 7);
    assert_eq!(snapshot.policy.supervision.reap_interval_ms.get(), 13);
    let (_handle, _supervisor) =
        crate::run_sources::channel(CancellationToken::new(), snapshot.policy).unwrap();
    assert_eq!(std::fs::read(&config).unwrap(), original);
}

#[test]
fn database_policy_reopens_without_rewriting_existing_configuration_or_collection() {
    use kyubi_core::configuration::ConfigurationRepository;
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let first = Backend::new(&config, None).unwrap();
    let collection = serde_json::to_vec(&first.collection).unwrap();
    drop(first);
    let mut db = kyubi_config::Database::open(
        &crate::settings::path(&config),
        crate::settings::bootstrap(),
        crate::log_view::now(),
    )
    .unwrap();
    let current = db.snapshot().unwrap();
    let mut policy = current.policy;
    policy.runtime.live_queue = std::num::NonZeroUsize::new(19).unwrap();
    policy.ui.freshness_ms = std::num::NonZeroU64::new(750).unwrap();
    policy.ui.business_catalog_capacity = std::num::NonZeroUsize::new(3).unwrap();
    db.update(
        current.revision,
        policy,
        ActorId::new("test").unwrap(),
        crate::log_view::now(),
    )
    .unwrap();
    drop(db);
    let next = Backend::new(&config, None).unwrap();
    assert_eq!(next.policy, policy);
    assert_eq!(
        kyubi_tui::theme::Settings::default()
            .with_policy(next.policy.ui)
            .policy(),
        policy.ui
    );
    assert_eq!(std::fs::read(&config).unwrap(), original);
    assert_eq!(serde_json::to_vec(&next.collection).unwrap(), collection);
}

#[test]
fn changed_security_policy_invalidates_an_existing_preparation_review() {
    use kyubi_core::configuration::ConfigurationRepository;
    let (dir, config) = fixture();
    let _backend = Backend::new(&config, None).unwrap();
    let trust = dir.path().join("new-identity");
    let draft = ConnectionPreviewDraft {
        id: "secure-new".into(),
        endpoint: "opc.tcp://localhost:4840".into(),
        trust_directory: trust.display().to_string(),
        adapter_settings: Default::default(),
    };
    let review = setup_security::review(&config, &draft, "client_identity", None).unwrap();
    let mut changed_tuning = draft.clone();
    changed_tuning
        .adapter_settings
        .insert("publishing_interval_ms".into(), "250".into());
    assert!(
        setup_security::execute(
            &config,
            &changed_tuning,
            "client_identity",
            &review.digest,
            None
        )
        .is_err()
    );
    assert!(!trust.exists());
    let mut db = kyubi_config::Database::open(
        &crate::settings::path(&config),
        crate::settings::bootstrap(),
        crate::log_view::now(),
    )
    .unwrap();
    let current = db.snapshot().unwrap();
    let mut policy = current.policy;
    policy.security.validity_days = std::num::NonZeroU32::new(365).unwrap();
    db.update(
        current.revision,
        policy,
        ActorId::new("test").unwrap(),
        crate::log_view::now(),
    )
    .unwrap();
    assert!(
        setup_security::execute(&config, &draft, "client_identity", &review.digest, None).is_err()
    );
    assert!(!trust.exists());
}

#[test]
fn registered_setup_schema_and_host_binding_reject_untested_or_unknown_settings() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let schema = backend.setup_adapters().unwrap().remove(0);
    schema.validate().unwrap();
    let mut draft = kyubi_core::connection_setup::SetupDraft {
        adapter: schema.id.clone(),
        values: [
            ("id".into(), "new-plc".into()),
            ("endpoint".into(), "opc.tcp://localhost".into()),
            ("trust_directory".into(), "C:/fixture".into()),
        ]
        .into(),
    };
    assert!(backend.review_setup(&draft).is_err());
    draft.adapter = "unregistered-vendor".into();
    assert!(backend.start_setup_test(&draft).is_err());
    draft.adapter = schema.id;
    draft
        .values
        .insert("password".into(), "never-accepted".into());
    assert!(backend.start_setup_test(&draft).is_err());
    assert!(!format!("{draft:?}").contains("never-accepted"));
}

#[test]
fn connection_preview_rejects_invalid_inputs_without_changing_configuration() {
    let (dir, config) = fixture();
    let before = std::fs::read(&config).unwrap();
    let mut draft = ConnectionPreviewDraft {
        id: "preview".into(),
        endpoint: "not-an-opc-ua-endpoint".into(),
        trust_directory: "relative-pki".into(),
        adapter_settings: Default::default(),
    };
    let error = preview_connection(&config, &draft).unwrap_err();
    assert!(error.to_string().contains("absolute path"));
    draft.trust_directory = dir.path().display().to_string();
    assert!(preview_connection(&config, &draft).is_err());
    assert_eq!(std::fs::read(&config).unwrap(), before);
}

#[test]
fn additional_connection_preserves_config_mapping_and_collection_through_reopen_and_apply() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut original = discover_fixture(&config, &mut backend, None, &report());
    let key = SignalKey::of(&original.catalog()[0]);
    original.answer_row(&key, MappingStatus::Confirmed).unwrap();
    backend.apply(&original).unwrap();
    let store = crate::state::store(&config);
    let config_before = std::fs::read(&config).unwrap();
    let mapping_before = std::fs::read(mapping_bundle::current(&store).unwrap().mapping).unwrap();
    let baseline = capture(&config, &store).unwrap();
    let retained_before = std::fs::read(&backend.path).unwrap();
    let draft = ConnectionPreviewDraft {
        id: "second-plc".into(),
        endpoint: "opc.tcp://127.0.0.1:4841".into(),
        trust_directory: dir.path().display().to_string(),
        adapter_settings: [
            ("browse_root".into(), "i=84".into()),
            ("browse_max_depth".into(), "3".into()),
            ("browse_max_nodes".into(), "17".into()),
            ("publishing_interval_ms".into(), "250".into()),
            ("subscription_lifetime_s".into(), "120".into()),
            ("reconnect_initial_ms".into(), "750".into()),
            ("reconnect_max_ms".into(), "45000".into()),
            ("reconnect_jitter_percent".into(), "25".into()),
            ("connect_timeout_ms".into(), "1500".into()),
            ("session_timeout_ms".into(), "4500".into()),
            ("subscription_close_timeout_ms".into(), "2500".into()),
            ("session_close_ms".into(), "750".into()),
            ("dead_session_ms".into(), "5000".into()),
            ("gap_heartbeat_s".into(), "7".into()),
            ("delivery_queue_max_mib".into(), "3".into()),
            ("delivery_queue_size".into(), "64".into()),
            ("delivery_queue_min_values".into(), "48".into()),
            ("delivery_queue_publish_margin".into(), "5".into()),
            ("source_output_capacity".into(), "1".into()),
            ("source_control_capacity".into(), "2".into()),
            ("monitored_items_per_call".into(), "1".into()),
            ("history_tags_per_read".into(), "1".into()),
            ("max_notifications_per_publish".into(), "7".into()),
            ("history_emitted_key_capacity".into(), "2".into()),
            ("history_chunk_values".into(), "17".into()),
            ("history_max_requests_per_s".into(), "4".into()),
            ("history_max_values_per_chunk".into(), "47".into()),
            ("history_retry_after_ms".into(), "750".into()),
            ("history_pause_poll_ms".into(), "5".into()),
            ("history_request_timeout_ms".into(), "11".into()),
            ("history_overall_timeout_ms".into(), "29".into()),
        ]
        .into(),
    };
    backend.verified_connection = Some(draft.clone());
    backend.save_connection_proposal(&draft).unwrap();
    {
        let store = crate::state::store(&config);
        let _competing_revision = crate::mapping_export::lock_destination(&store).unwrap();
        assert!(backend.review_first_connection(&draft).is_err());
    }
    let review = backend.review_first_connection(&draft).unwrap();
    backend
        .confirm_first_connection(&draft, &review.digest)
        .unwrap();
    assert_eq!(std::fs::read(&backend.path).unwrap(), retained_before);
    let refreshed = backend.resume().unwrap().unwrap();
    assert_eq!(
        refreshed.workspace.base().collection_digest,
        collection_head(&config, &store).unwrap()
    );
    assert_eq!(std::fs::read(&config).unwrap(), config_before);
    assert_eq!(
        std::fs::read(mapping_bundle::current(&store).unwrap().mapping).unwrap(),
        mapping_before
    );
    assert_eq!(
        serde_json::to_value(&capture(&config, &store).unwrap().devices[0]).unwrap(),
        serde_json::to_value(&baseline.devices[0]).unwrap()
    );
    let active = load(&config).unwrap();
    assert_eq!(active.opcua.devices.len(), 2);
    assert_eq!(active.opcua.devices[0].channels.len(), 1);
    assert!(active.opcua.devices[1].channels.is_empty());
    drop(backend);
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    assert!(
        backend
            .connections()
            .iter()
            .any(|connection| connection.id.as_str() == "second-plc")
    );
    let channels = load_for_edit(&config).unwrap();
    let restored_device = &channels.opcua.devices[1];
    assert_eq!(restored_device.read_limits.source_output_capacity.get(), 1);
    assert_eq!(restored_device.read_limits.source_control_capacity.get(), 2);
    assert_eq!(
        restored_device.read_limits.monitored_items_per_call.get(),
        1
    );
    assert_eq!(restored_device.read_limits.history_tags_per_read.get(), 1);
    assert_eq!(
        restored_device
            .read_limits
            .max_notifications_per_publish
            .get(),
        7
    );
    assert_eq!(restored_device.history.emitted_key_capacity.get(), 2);
    assert_eq!(restored_device.history.chunk_values.get(), 17);
    assert_eq!(restored_device.history.max_requests_per_s.get(), 4);
    assert_eq!(restored_device.history.max_values_per_chunk.get(), 47);
    assert_eq!(restored_device.history.retry_after_ms.get(), 750);
    assert_eq!(restored_device.history.pause_poll_ms.get(), 5);
    assert_eq!(restored_device.history.request_timeout_ms.get(), 11);
    assert_eq!(restored_device.history.overall_timeout_ms.get(), 29);
    assert_eq!(
        restored_device.delivery_queue_policy.minimum_values().get(),
        48
    );
    assert_eq!(
        restored_device.delivery_queue_policy.publish_margin().get(),
        5
    );
    assert_eq!(
        restored_device.publishing_interval,
        Duration::from_millis(250)
    );
    assert_eq!(
        restored_device.reconnect.initial,
        Duration::from_millis(750)
    );
    assert_eq!(
        restored_device.timeouts.connect,
        Duration::from_millis(1500)
    );
    assert_eq!(restored_device.gap_heartbeat, Duration::from_secs(7));
    assert_eq!(
        restored_device.delivery_queue_max_bytes.get(),
        3 * 1024 * 1024
    );
    let restored = &channels.opcua.devices[1].browse;
    assert_eq!(restored.root.to_string(), "i=84");
    assert_eq!(restored.max_depth.get(), 3);
    assert_eq!(restored.max_nodes.get(), 17);
    let discovered = merge_discovery(
        &config,
        &DeviceId::new("second-plc").unwrap(),
        None,
        &channels,
        &report(),
        &Default::default(),
        &mut backend.collection,
    )
    .unwrap();
    backend.collection = discovered.collection;
    let mut selected = discovered.draft;
    let key = SignalKey {
        device: DeviceId::new("second-plc").unwrap(),
        address: ChannelAddress::new("nsu=urn:line;s=A").unwrap(),
    };
    selected.select(key.clone(), true).unwrap();
    selected.collect_selected(true);
    backend.apply(&selected).unwrap();
    let active = load(&config).unwrap();
    assert_eq!(active.opcua.devices[0].channels.len(), 1);
    assert_eq!(active.opcua.devices[1].channels.len(), 1);
    assert_eq!(std::fs::read(&config).unwrap(), config_before);
    mapping_commit::verify_active(&store).unwrap();
}

#[test]
fn live_secured_setup_collects_and_seals_from_the_reopened_connection() {
    use kyubi_core::{LogStore as _, Source as _};
    let Some(endpoint) = std::env::var_os("KYUBI_TEST_OPCUA_SETUP_ENDPOINT") else {
        return;
    };
    let certificate =
        std::env::var_os("KYUBI_TEST_OPCUA_SETUP_CERT").expect("public fixture server certificate");
    let (dir, config) = fixture();
    let edge = Channels::load(&config).unwrap().edge_id(None).unwrap();
    let mut backend = Backend::new(&config, Some("fixture-operator".into())).unwrap();
    let mut setup = kyubi_core::connection_setup::SetupDraft {
        adapter: "opcua".into(),
        values: [
            ("id".into(), "second-plc".into()),
            ("endpoint".into(), endpoint.to_str().unwrap().into()),
            ("trust_directory".into(), String::new()),
        ]
        .into(),
    };
    setup.values.extend([
        ("browse_root".into(), "i=85".into()),
        ("browse_max_depth".into(), "10".into()),
        ("browse_max_nodes".into(), "10000".into()),
    ]);
    let mut defaults = backend
        .setup_adapters()
        .unwrap()
        .remove(0)
        .initial_draft()
        .unwrap();
    defaults.values.extend(setup.values);
    setup = defaults;
    let draft = opcua_setup_draft(&config, &setup).unwrap();
    let pki = Path::new(&draft.trust_directory);
    assert!(!pki.exists());
    let review = backend
        .review_setup_action(&setup, "client_identity")
        .unwrap();
    assert!(!pki.exists());
    backend
        .start_setup_action(&setup, "client_identity", &review.digest)
        .unwrap();
    wait_setup_action(&mut backend).unwrap();
    backend.start_connection_preview(&draft).unwrap();
    assert!(
        wait_connection_test(&mut backend)
            .unwrap_err()
            .contains("not trusted")
    );
    let review = backend.review_setup_action(&setup, "trust_server").unwrap();
    let expected = mapping_commit::digest_of(&std::fs::read(certificate).unwrap());
    assert!(
        review
            .report
            .details
            .iter()
            .any(|(label, value)| label == "SHA-256" && value == &expected)
    );
    let store = opcua::crypto::CertificateStore::new(pki);
    assert_eq!(
        std::fs::read_dir(store.trusted_certs_dir())
            .unwrap()
            .count(),
        0
    );
    backend
        .start_setup_action(&setup, "trust_server", &review.digest)
        .unwrap();
    wait_setup_action(&mut backend).unwrap();
    assert_eq!(
        std::fs::read_dir(store.trusted_certs_dir())
            .unwrap()
            .count(),
        1
    );
    backend.start_connection_preview(&draft).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(100);
    loop {
        if let Some(result) = backend.poll_connection_preview() {
            result.unwrap();
            break;
        }
        assert!(std::time::Instant::now() < deadline, "setup test deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
    backend.save_connection_proposal(&draft).unwrap();
    let review = backend.review_first_connection(&draft).unwrap();
    backend
        .confirm_first_connection(&draft, &review.digest)
        .unwrap();
    drop(backend);
    let mut backend = Backend::new(&config, Some("fixture-operator".into())).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let channels = load_for_edit(&config).unwrap();
    let device = crate::browse::find(&channels.opcua, "second-plc").unwrap();
    let report = runtime
        .block_on(crate::browse::with_session(
            device,
            &edge,
            async |session| {
                Ok(
                    kyubi_connectors::opcua::browse(session, &device.browse, Default::default())
                        .await?,
                )
            },
        ))
        .unwrap();
    let point = report
        .variables
        .iter()
        .find(|variable| variable.node.to_string().contains("StepUp"))
        .expect("fixture counter");
    let selected_key = SignalKey {
        device: device.id.clone(),
        address: ChannelAddress::new(point.node.to_string()).unwrap(),
    };
    let found = merge_discovery(
        &config,
        &device.id,
        None,
        &channels,
        &report,
        &Default::default(),
        &mut backend.collection,
    )
    .unwrap();
    backend.collection = found.collection;
    let mut selected = found.draft;
    selected.select(selected_key.clone(), true).unwrap();
    selected.collect_selected(true);
    backend.apply(&selected).unwrap();
    drop(backend);
    let active = load(&config).unwrap();
    let device = crate::browse::find(&active.opcua, "second-plc")
        .unwrap()
        .clone();
    assert_eq!(device.channels.len(), 1);
    let channel = device.channels[0].source_channel(&device.id).id();
    let wal_dir = dir.path().join("live-wal");
    runtime.block_on(async {
        let mut source=kyubi_connectors::opcua::OpcUaSource::new(device,edge.clone(),kyubi_core::RunId::new(1),Arc::new(kyubi_connectors::SystemClock::new()),Arc::new(crate::log_view::NoAlarms));
        source.connect().await.unwrap();
        let stop=CancellationToken::new();
        let mut stream=source.run(Box::pin(stop.clone().cancelled_owned()));
        let reading=tokio::time::timeout(Duration::from_secs(30),async {
            loop {
                let event=std::future::poll_fn(|cx|stream.as_mut().poll_next(cx)).await.unwrap().unwrap();
                if matches!(&event,kyubi_core::SourceEvent::Reading(value) if value.channel.id()==channel) {break event;}
            }
        }).await.unwrap();
        stop.cancel();
        tokio::time::timeout(Duration::from_secs(15),async {while std::future::poll_fn(|cx|stream.as_mut().poll_next(cx)).await.is_some() {}}).await.unwrap();
        drop(stream);
        let config=kyubi_wal::WalConfig::builder(&wal_dir,kyubi_core::LogId::raw(edge),kyubi_wal::LogMode::Sealing,Arc::new(crate::log_view::NoAlarms)).build().unwrap();
        let mut wal=kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(config).await.unwrap();
        assert_eq!(wal.append(vec![kyubi_core::Record::from(reading)]).await.unwrap().len(),1);
        wal.close().await.unwrap();
    });
    crate::log_view::verify_to(&wal_dir, &mut Vec::new()).unwrap();
}

fn wait_setup_action(
    backend: &mut Backend,
) -> Result<kyubi_core::connection_setup::SetupReport, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(100);
    loop {
        if let Some(result) = backend.poll_setup_action() {
            return result;
        }
        assert!(std::time::Instant::now() < deadline, "local setup deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn wait_connection_test(backend: &mut Backend) -> Result<String, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(100);
    loop {
        if let Some(result) = backend.poll_connection_preview() {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "connection test deadline"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn certificate_preparation_requires_confirmation_and_preserves_existing_identity() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let mut setup = kyubi_core::connection_setup::SetupDraft {
        adapter: "opcua".into(),
        values: [
            ("id".into(), "new".into()),
            ("endpoint".into(), "opc.tcp://localhost:4840".into()),
            ("trust_directory".into(), String::new()),
        ]
        .into(),
    };
    setup.values.extend([
        ("browse_root".into(), "i=85".into()),
        ("browse_max_depth".into(), "10".into()),
        ("browse_max_nodes".into(), "10000".into()),
    ]);
    let mut defaults = backend
        .setup_adapters()
        .unwrap()
        .remove(0)
        .initial_draft()
        .unwrap();
    defaults.values.extend(setup.values);
    setup = defaults;
    setup.values.extend([
        (
            "certificate_subject_common_name".into(),
            "Requested client".into(),
        ),
        (
            "certificate_subject_organization".into(),
            "Example, Incorporated".into(),
        ),
        (
            "certificate_subject_organizational_unit".into(),
            "Quality + engineering".into(),
        ),
        ("certificate_subject_country".into(), "US".into()),
        ("certificate_subject_state".into(), "Ohio".into()),
    ]);
    let draft = opcua_setup_draft(&config, &setup).unwrap();
    let store = opcua::crypto::CertificateStore::new(Path::new(&draft.trust_directory));
    let review = backend
        .review_setup_action(&setup, "client_identity")
        .unwrap();
    assert!(
        review
            .report
            .details
            .iter()
            .any(|(label, value)| label == "Requested subject"
                && value.contains("US")
                && value.contains("Example, Incorporated"))
    );
    assert!(!Path::new(&draft.trust_directory).exists());
    backend
        .start_setup_action(&setup, "client_identity", "stale-review")
        .unwrap();
    assert!(wait_setup_action(&mut backend).is_err());
    assert!(!Path::new(&draft.trust_directory).exists());
    backend
        .start_setup_action(&setup, "client_identity", &review.digest)
        .unwrap();
    let result = wait_setup_action(&mut backend).unwrap();
    let material = std::fs::read(store.own_certificate_path()).unwrap();
    let subject = opcua::crypto::X509::from_der(&material)
        .unwrap()
        .subject_name();
    assert!(subject.contains("CN=Requested client"), "{subject}");
    assert!(subject.contains("C=US"), "{subject}");
    assert!(subject.contains("ST=Ohio"), "{subject}");
    assert!(result.details.iter().any(|(label, _)| label == "SHA-256"));
    let before = (
        file_digest(&store.own_certificate_path()).unwrap(),
        file_digest(&store.own_private_key_path()).unwrap(),
    );
    let review = backend
        .review_setup_action(&setup, "client_identity")
        .unwrap();
    backend
        .start_setup_action(&setup, "client_identity", &review.digest)
        .unwrap();
    wait_setup_action(&mut backend).unwrap();
    assert_eq!(
        before,
        (
            file_digest(&store.own_certificate_path()).unwrap(),
            file_digest(&store.own_private_key_path()).unwrap()
        )
    );
    std::fs::remove_file(store.own_certificate_path()).unwrap();
    assert!(
        backend
            .review_setup_action(&setup, "client_identity")
            .is_err()
    );
    assert_eq!(
        file_digest(&store.own_private_key_path()).unwrap(),
        before.1
    );
}

#[test]
fn server_trust_is_pinned_to_the_observed_connection_and_refuses_changed_material() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let mut setup = kyubi_core::connection_setup::SetupDraft {
        adapter: "opcua".into(),
        values: [
            ("id".into(), "new".into()),
            ("endpoint".into(), "opc.tcp://localhost:4840".into()),
            (
                "trust_directory".into(),
                dir.path().join("pki").display().to_string(),
            ),
        ]
        .into(),
    };
    setup.values.extend([
        ("browse_root".into(), "i=85".into()),
        ("browse_max_depth".into(), "10".into()),
        ("browse_max_nodes".into(), "10000".into()),
    ]);
    let mut defaults = backend
        .setup_adapters()
        .unwrap()
        .remove(0)
        .initial_draft()
        .unwrap();
    defaults.values.extend(setup.values);
    setup = defaults;
    let draft = opcua_setup_draft(&config, &setup).unwrap();
    let store = opcua::crypto::CertificateStore::new(Path::new(&draft.trust_directory));
    store.ensure_pki_path().unwrap();
    assert!(backend.review_setup_action(&setup, "trust_server").is_err());
    let now = std::time::SystemTime::now();
    let made = certificate_fixture::server_certificate(
        dir.path(),
        "urn:kyubi:setup-fixture",
        now - Duration::from_secs(60),
        now + Duration::from_secs(3600),
    );
    let bytes = made.der;
    let certificate = opcua::crypto::X509::from_der(&bytes).unwrap();
    let wrong_host =
        kyubi_connectors::opcua::OpcUaDevice::builder("new", "opc.tcp://wrong.invalid:4840")
            .secured_strongest(true, dir.path())
            .build()
            .unwrap();
    assert!(matches!(
        kyubi_connectors::opcua::inspect_server_certificate(
            &wrong_host,
            &bytes,
            crate::log_view::now()
        ),
        Err(kyubi_connectors::opcua::SessionError::ServerCertificateHostname { .. })
    ));
    let correct_host =
        kyubi_connectors::opcua::OpcUaDevice::builder("new", "opc.tcp://localhost:4840")
            .secured_strongest(true, dir.path())
            .build()
            .unwrap();
    let expired = kyubi_core::TimestampMs::new(
        certificate
            .not_after()
            .unwrap()
            .timestamp_millis()
            .saturating_add(1),
    );
    assert!(matches!(
        kyubi_connectors::opcua::inspect_server_certificate(&correct_host, &bytes, expired),
        Err(kyubi_connectors::opcua::SessionError::ServerCertificateExpired { .. })
    ));
    let name = opcua::crypto::CertificateStore::cert_file_name(&certificate);
    let rejected = store.rejected_certs_dir().join(&name);
    let target = store.trusted_certs_dir().join(&name);
    std::fs::write(&rejected, &bytes).unwrap();
    let error = anyhow::Error::new(
        kyubi_connectors::opcua::SessionError::ServerCertificateUntrusted {
            thumbprint: certificate.thumbprint().as_hex_string(),
            file: rejected.clone(),
        },
    );
    *backend.observed_certificate.lock().unwrap() =
        setup_security::observed(&config, &draft, &error);
    let review = backend.review_setup_action(&setup, "trust_server").unwrap();
    assert!(!target.exists());
    std::fs::write(&rejected, b"changed").unwrap();
    assert!(backend.review_setup_action(&setup, "trust_server").is_err());
    backend
        .start_setup_action(&setup, "trust_server", &review.digest)
        .unwrap_err();
    assert!(!target.exists());
    std::fs::write(&rejected, &bytes).unwrap();
    let mut changed = setup.clone();
    changed
        .values
        .insert("endpoint".into(), "opc.tcp://other.invalid:4840".into());
    assert!(
        backend
            .review_setup_action(&changed, "trust_server")
            .is_err()
    );
    std::fs::write(&target, b"existing-trust").unwrap();
    assert!(backend.review_setup_action(&setup, "trust_server").is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"existing-trust");
    std::fs::remove_file(&target).unwrap();
    backend
        .start_setup_action(&setup, "trust_server", &review.digest)
        .unwrap();
    wait_setup_action(&mut backend).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), bytes);
    assert!(!rejected.exists());
    assert!(!store.own_private_key_path().exists());
}

#[test]
fn additional_connection_rejects_duplicate_stale_and_retained_draft_without_mutation() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let draft = ConnectionPreviewDraft {
        id: "second-plc".into(),
        endpoint: "opc.tcp://127.0.0.1:4841".into(),
        trust_directory: dir.path().display().to_string(),
        adapter_settings: Default::default(),
    };
    backend.verified_connection = Some(draft.clone());
    backend.save_connection_proposal(&draft).unwrap();
    let review = backend.review_first_connection(&draft).unwrap();
    let changed = format!(
        "{}\n# concurrent edit\n",
        std::fs::read_to_string(&config).unwrap()
    );
    std::fs::write(&config, &changed).unwrap();
    assert!(
        backend
            .confirm_first_connection(&draft, &review.digest)
            .is_err()
    );
    assert!(
        mapping_bundle::current_name(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
    std::fs::write(dir.path().join("state").join(DRAFT), b"retained").unwrap();
    assert!(backend.review_first_connection(&draft).is_err());
    std::fs::remove_file(dir.path().join("state").join(DRAFT)).unwrap();
    let mut duplicate = draft.clone();
    duplicate.id = "plc".into();
    backend.verified_connection = Some(duplicate.clone());
    backend.save_connection_proposal(&duplicate).unwrap();
    assert!(backend.review_first_connection(&duplicate).is_err());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), changed);
}

#[test]
fn additional_connection_cli_reviews_then_commits_the_same_combined_revision() {
    let (dir, config) = fixture();
    let before = std::fs::read(&config).unwrap();
    let draft = ConnectionPreviewDraft {
        id: "cli-plc".into(),
        endpoint: "opc.tcp://127.0.0.1:4841".into(),
        trust_directory: dir.path().display().to_string(),
        adapter_settings: Default::default(),
    };
    let proposal = write_connection_proposal(&crate::state::dir(&config), &draft).unwrap();
    add_first_connection(&config, &proposal, None).unwrap();
    assert!(
        mapping_bundle::current_name(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
    let review = additional_connection_candidate(&config, &proposal).unwrap();
    add_first_connection(&config, &proposal, Some(&review.digest)).unwrap();
    assert_eq!(std::fs::read(&config).unwrap(), before);
    assert_eq!(load(&config).unwrap().opcua.devices.len(), 2);
}

#[test]
fn connection_save_requires_tested_settings_and_leaves_active_config_intact() {
    let (dir, config) = fixture();
    let before = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let mut draft = ConnectionPreviewDraft {
        id: "preview".into(),
        endpoint: "opc.tcp://localhost".into(),
        trust_directory: dir.path().display().to_string(),
        adapter_settings: Default::default(),
    };
    assert!(backend.save_connection_proposal(&draft).is_err());
    backend.verified_connection = Some(draft.clone());
    let saved = backend.save_connection_proposal(&draft).unwrap();
    assert!(saved.contains("Saved inactive proposal"));
    assert_eq!(backend.save_connection_proposal(&draft).unwrap(), saved);
    draft.endpoint = "opc.tcp://other-host".into();
    assert!(backend.save_connection_proposal(&draft).is_err());
    assert_eq!(std::fs::read(&config).unwrap(), before);
}

#[test]
fn first_connection_preserves_explicit_empty_seed_arrays_and_comments() {
    for section in [
        "",
        "[opcua]\n",
        "[opcua]\ndevice = [] # retained tail\n",
        "[opcua]\ndevice = [\n# retained inside array\n]\n",
        "opcua = { device = [] }\n",
        "opcua.device = []\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        let state = dir.path().join("state");
        let original = format!(
            "# retained heading\n{section}\n[edge]\nid = \"seed-check\"\nstate_dir = {:?}\n# retained end\n",
            state
        );
        std::fs::write(&config, &original).unwrap();
        let draft = ConnectionPreviewDraft {
            id: "first".into(),
            endpoint: "opc.tcp://localhost:4840".into(),
            trust_directory: dir.path().display().to_string(),
            adapter_settings: Default::default(),
        };
        let proposal = write_connection_proposal(&state, &draft).unwrap();
        let (digest, candidate, _) = first_connection_candidate(&config, &proposal).unwrap();
        for comment in original
            .lines()
            .filter(|line| line.trim_start().starts_with('#'))
        {
            assert!(candidate.contains(comment));
        }
        assert!(candidate.contains("# retained tail") == original.contains("# retained tail"));
        let mut expected: toml::Value = toml::from_str(&original).unwrap();
        if let Some(table) = expected
            .get_mut("opcua")
            .and_then(toml::Value::as_table_mut)
        {
            table.remove("device");
        }
        let mut actual: toml::Value = toml::from_str(&candidate).unwrap();
        actual
            .get_mut("opcua")
            .unwrap()
            .as_table_mut()
            .unwrap()
            .remove("device");
        if expected.get("opcua").is_none() {
            expected
                .as_table_mut()
                .unwrap()
                .insert("opcua".into(), toml::Value::Table(Default::default()));
        }
        assert_eq!(actual, expected);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), original);
        let changed = format!("{original}\n# concurrent edit\n");
        std::fs::write(&config, &changed).unwrap();
        assert!(confirm_connection(&config, &proposal, &digest).is_err());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), changed);
        let (digest, _, _) = first_connection_candidate(&config, &proposal).unwrap();
        confirm_connection(&config, &proposal, &digest).unwrap();
        assert_eq!(
            Channels::load(&config).unwrap().opcua.devices[0]
                .id
                .as_str(),
            "first"
        );
    }
}

#[test]
fn first_connection_confirmation_preserves_config_and_rejects_a_stale_review() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    let state = dir.path().join("state");
    let original = format!(
        "# Keep this comment\n[edge]\nid = \"test-edge\"\nstate_dir = {:?}\n",
        state
    );
    std::fs::write(&config, &original).unwrap();
    let draft = ConnectionPreviewDraft {
        id: "new-plc".into(),
        endpoint: "opc.tcp://localhost".into(),
        trust_directory: dir.path().display().to_string(),
        adapter_settings: [
            ("browse_root".into(), "i=84".into()),
            ("browse_max_depth".into(), "4".into()),
            ("browse_max_nodes".into(), "19".into()),
            ("publishing_interval_ms".into(), "250".into()),
            ("subscription_lifetime_s".into(), "120".into()),
            ("reconnect_initial_ms".into(), "750".into()),
            ("reconnect_max_ms".into(), "45000".into()),
            ("reconnect_jitter_percent".into(), "25".into()),
            ("connect_timeout_ms".into(), "1500".into()),
            ("session_timeout_ms".into(), "4500".into()),
            ("subscription_close_timeout_ms".into(), "2500".into()),
            ("session_close_ms".into(), "750".into()),
            ("dead_session_ms".into(), "5000".into()),
            ("gap_heartbeat_s".into(), "7".into()),
            ("delivery_queue_max_mib".into(), "3".into()),
            ("delivery_queue_size".into(), "64".into()),
            ("delivery_queue_min_values".into(), "48".into()),
            ("delivery_queue_publish_margin".into(), "5".into()),
            ("source_output_capacity".into(), "1".into()),
            ("source_control_capacity".into(), "2".into()),
            ("monitored_items_per_call".into(), "1".into()),
            ("history_tags_per_read".into(), "1".into()),
            ("max_notifications_per_publish".into(), "7".into()),
            ("history_emitted_key_capacity".into(), "2".into()),
            ("history_chunk_values".into(), "17".into()),
            ("history_max_requests_per_s".into(), "4".into()),
            ("history_max_values_per_chunk".into(), "47".into()),
            ("history_retry_after_ms".into(), "750".into()),
            ("history_pause_poll_ms".into(), "5".into()),
            ("history_request_timeout_ms".into(), "11".into()),
            ("history_overall_timeout_ms".into(), "29".into()),
        ]
        .into(),
    };
    let proposal = write_connection_proposal(&state, &draft).unwrap();
    let (reviewed, _, _) = first_connection_candidate(&config, &proposal).unwrap();
    let edited = format!("{original}\n# Concurrent edit\n");
    std::fs::write(&config, &edited).unwrap();
    assert!(add_first_connection(&config, &proposal, Some(&reviewed)).is_err());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), edited);
    let mut backend = Backend::new(&config, None).unwrap();
    backend.verified_connection = Some(draft.clone());
    backend.save_connection_proposal(&draft).unwrap();
    let review = backend.review_first_connection(&draft).unwrap();
    backend
        .confirm_first_connection(&draft, &review.digest)
        .unwrap();
    assert!(
        backend
            .connections()
            .iter()
            .any(|connection| connection.id.as_str() == draft.id)
    );
    let applied = std::fs::read_to_string(&config).unwrap();
    assert!(applied.starts_with(&edited));
    let channels = Channels::load(&config).unwrap();
    let [device] = channels.opcua.devices.as_slice() else {
        panic!("expected one configured device");
    };
    assert_eq!(device.id.as_str(), draft.id);
    assert_eq!(device.browse.root.to_string(), "i=84");
    assert_eq!(device.browse.max_depth.get(), 4);
    assert_eq!(device.browse.max_nodes.get(), 19);
    assert_eq!(device.read_limits.source_output_capacity.get(), 1);
    assert_eq!(device.read_limits.source_control_capacity.get(), 2);
    assert_eq!(device.read_limits.monitored_items_per_call.get(), 1);
    assert_eq!(device.read_limits.history_tags_per_read.get(), 1);
    assert_eq!(device.read_limits.max_notifications_per_publish.get(), 7);
    assert_eq!(device.history.emitted_key_capacity.get(), 2);
    assert_eq!(device.history.chunk_values.get(), 17);
    assert_eq!(device.history.max_requests_per_s.get(), 4);
    assert_eq!(device.history.max_values_per_chunk.get(), 47);
    assert_eq!(device.history.retry_after_ms.get(), 750);
    assert_eq!(device.history.pause_poll_ms.get(), 5);
    assert_eq!(device.history.request_timeout_ms.get(), 11);
    assert_eq!(device.history.overall_timeout_ms.get(), 29);
    assert_eq!(device.delivery_queue_policy.minimum_values().get(), 48);
    assert_eq!(device.delivery_queue_policy.publish_margin().get(), 5);
    assert_eq!(device.publishing_interval, Duration::from_millis(250));
    assert_eq!(device.subscription_lifetime_count, 480);
    assert_eq!(device.timeouts.dead_session, Duration::from_millis(5000));
    assert_eq!(device.gap_heartbeat, Duration::from_secs(7));
    assert!(device.channels.is_empty());
    assert!(
        backend
            .confirm_first_connection(&draft, &review.digest)
            .is_err()
    );
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            r#"[edge]
id = "test-edge"
enterprise = "gis"
site = "pbg"
standards = ["isa95", "isa88"]
state_dir = {:?}
[[opcua.device]]
id = "plc"
endpoint = "opc.tcp://127.0.0.1:9"
security = {{ mode = "none", acknowledge_insecure = true }}
[[opcua.device.channel]]
node = "nsu=urn:line;s=A"
encoding = "f64be"
sampling_interval_ms = 100
queue_size = 40
"#,
            dir.path().join("state")
        ),
    )
    .unwrap();
    (dir, config)
}
fn report() -> BrowseReport {
    BrowseReport {
        root: "i=85".parse().unwrap(),
        variables: [("A", "LT-201"), ("B", "TT-201")]
            .iter()
            .map(|(node, name)| BrowsedVariable {
                node: format!("nsu=urn:line;s={node}").parse().unwrap(),
                path: vec![
                    "Mixing Area".into(),
                    "U200".into(),
                    "TK-201".into(),
                    (*name).into(),
                ],
                parent_type: Some("TankType".into()),
                data_type: "Double".into(),
                value_rank: ValueRank::SCALAR,
                suggested: PayloadEncoding::F64Be,
            })
            .collect(),
        nodes_found: 5,
        limits_reached: vec![],
        skipped: vec![],
    }
}
fn discover_fixture(
    config: &Path,
    backend: &mut Backend,
    old: Option<MappingWorkspace>,
    report: &BrowseReport,
) -> MappingWorkspace {
    let channels = load_for_edit(config).unwrap();
    let id = DeviceId::new("plc").unwrap();
    let found = merge_discovery(
        config,
        &id,
        old,
        &channels,
        report,
        &std::collections::HashMap::new(),
        &mut backend.collection,
    )
    .unwrap();
    backend.collection = found.collection;
    found.draft
}
#[test]
fn browse_suggestions_do_not_enable_or_approve_new_signals_and_refresh_preserves_edits() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    let a = SignalKey::of(&draft.catalog()[0]);
    let b = SignalKey::of(&draft.catalog()[1]);
    assert_eq!(draft.review().entries().len(), 2);
    assert_eq!(draft.review().counts().yes, 0);
    assert_eq!(draft.review().entries()[0].row.signal, "level");
    assert_eq!(draft.review().entries()[1].row.signal, "temperature");
    assert!(draft.is_collected(&a));
    assert!(!draft.is_collected(&b));
    draft.answer_row(&a, MappingStatus::Confirmed).unwrap();
    draft.edit_row(&a, RowField::Signal, "fill-level").unwrap();
    draft.select(a.clone(), true).unwrap();
    draft.edit_selected(SharedField::Area, "custom");
    draft.collect_selected(false);
    draft.clear_selection();
    draft.select(b.clone(), true).unwrap();
    draft.collect_selected(true);
    draft.clear_selection();
    let base = draft.base().clone();
    let refreshed = discover_fixture(&config, &mut backend, Some(draft), &report());
    assert_eq!(refreshed.base(), &base);
    assert_eq!(refreshed.review().counts().yes, 1);
    assert_eq!(refreshed.review().entries()[0].row.signal, "fill-level");
    assert_eq!(refreshed.review().entries()[0].row.area, "custom");
    assert!(!refreshed.is_collected(&a));
    assert!(refreshed.is_collected(&b));
}
#[test]
fn retained_draft_roundtrip_preserves_answers_collection_and_original_bases_and_guards_external_edits()
 {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    draft.select_filtered(&ReviewFilter::default());
    draft.collect_selected(true);
    draft.answer_selected(MappingStatus::Confirmed);
    draft.edit_selected(SharedField::ProcessUnit, "u250");
    backend.save(&draft).unwrap();
    let path = backend.path.clone();
    let base = draft.base().clone();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("endpoint"));
    assert!(Backend::new(&config, None).is_err());
    drop(backend);
    let mut reopened = Backend::new(&config, Some("tester".into())).unwrap();
    let resumed = reopened.resume().unwrap().unwrap();
    assert!(resumed.saved);
    assert_eq!(resumed.workspace.base(), &base);
    assert_eq!(resumed.workspace.collection().len(), 2);
    assert_eq!(resumed.workspace.original_collection().len(), 1);
    assert_eq!(resumed.workspace.review().counts().yes, 2);
    assert_eq!(resumed.workspace.review().entries()[0].row.unit, "u250");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}\n")).unwrap();
    assert!(
        reopened
            .save(&resumed.workspace)
            .unwrap_err()
            .contains("changed outside")
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), format!("{text}\n"));
}
#[test]
fn apply_uses_combined_transaction_rebases_only_after_success_and_stale_preview_is_refused() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    draft.select_filtered(&ReviewFilter::default());
    draft.collect_selected(true);
    draft.answer_selected(MappingStatus::Confirmed);
    let text = backend.preview(&draft).unwrap();
    assert!(text.contains("Whole workspace: 2 rows"));
    assert!(text.contains("Run validates this revision live"));
    let applied = backend.apply(&draft).unwrap();
    assert!(applied.saved);
    assert_ne!(applied.workspace.base(), draft.base());
    let store = crate::state::store(&config);
    mapping_commit::verify_active(&store).unwrap();
    assert!(backend.preview(&draft).unwrap_err().contains("re-export"));
    let file = mapping_bundle::current(&store).unwrap().mapping;
    let bytes = std::fs::read(file).unwrap();
    let rows = kyubi_mapping_csv::read_mapping(&bytes).unwrap();
    assert!(rows.iter().all(|r| r.status == "confirmed"));
    let configured = sources(&load(&config).unwrap());
    assert_eq!(configured.len(), 2);
    assert_eq!(configured[1].address.as_str(), "nsu=urn:line;s=B");
    let audit = crate::mapping_history::last(&crate::mapping_history::dir_beside(&store))
        .unwrap()
        .unwrap();
    assert_eq!(audit.by, ActorId::new("tester").unwrap());
    assert_eq!(audit.approved.row, 2);
}
#[test]
fn partial_discovery_preserves_unseen_collection_and_unreadable_metadata_is_visible() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let draft = discover_fixture(&config, &mut backend, None, &report());
    let mut partial = report();
    partial.variables.clear();
    partial.limits_reached = vec![LimitReached::Nodes];
    let kept = discover_fixture(&config, &mut backend, Some(draft), &partial);
    assert_eq!(kept.collection().len(), 1);
    assert_eq!(kept.review().entries().len(), 2);
    assert!(
        kept.review()
            .entries()
            .iter()
            .all(|e| e.row.not_found.is_empty())
    );
    let mut unreadable = report();
    unreadable.skipped.push(kyubi_connectors::opcua::Skipped {
        node: "nsu=urn:line;s=Unreadable".into(),
        reason: kyubi_connectors::opcua::SkipReason::AttributesUnreadable(
            opcua::types::StatusCode::BadSecurityModeInsufficient,
        ),
    });
    let found = discover_fixture(&config, &mut backend, Some(kept), &unreadable);
    assert_eq!(found.review().entries().len(), 3);
    assert_eq!(found.collection().len(), 1);
    assert_eq!(found.review().counts().no, 1);
}
#[tokio::test]
async fn discovery_future_has_a_deadline_and_cancellation_preempts_pending_io() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let start = std::time::Instant::now();
    let pending = std::future::pending::<anyhow::Result<()>>();
    assert!(
        browse_bounded(cancel, Duration::from_secs(90), pending)
            .await
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    let pending = std::future::pending::<anyhow::Result<()>>();
    let error = browse_bounded(CancellationToken::new(), Duration::from_millis(10), pending)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("exceeded"));
}
#[test]
fn cancel_discards_late_completion_and_unreadable_retained_draft_is_not_overwritten() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    backend.worker = Some(rx);
    backend.cancel();
    assert!(backend.poll().is_none());
    assert!(tx.send(Err("late".into())).is_err());
    std::fs::write(&backend.path, "not json").unwrap();
    drop(backend);
    let mut reopened = Backend::new(&config, None).unwrap();
    assert!(reopened.resume().is_err());
    assert!(
        reopened
            .browse(&DeviceId::new("plc").unwrap(), None)
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(&reopened.path).unwrap(), "not json");
}

#[test]
fn excel_roundtrip_retains_independent_collection_then_applies_with_same_transaction() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let draft = discover_fixture(&config, &mut backend, None, &report());
    backend.save(&draft).unwrap();
    let path = backend.path.clone();
    let original = std::fs::read(&path).unwrap();
    let base = draft.base().clone();
    drop(backend);
    let book = dir.path().join("workspace.xlsx");
    export_book(&config, &book).unwrap();
    let schema = MappingSchema::current();
    let mut data =
        kyubi_mapping_xlsx::read_workbook(&schema, &std::fs::read(&book).unwrap()).unwrap();
    for row in &mut data.rows {
        row.status = "confirmed".into();
        row.unit = "u250".into();
    }
    for c in &mut data.workspace.as_mut().unwrap().collection {
        c.enabled = c.address.ends_with("s=A");
    }
    std::fs::write(
        &book,
        kyubi_mapping_xlsx::write_workbook(&schema, &data, &crate::ontology::allowed_values(None))
            .unwrap(),
    )
    .unwrap();
    let mut args = crate::cli::WorkspaceBookImportArgs {
        file: book.clone(),
        save: false,
        yes: false,
        by: Some("tester".into()),
    };
    import_book(&config, &args).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(
        mapping_bundle::current_name(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
    args.save = true;
    import_book(&config, &args).unwrap();
    let mut reopened = Backend::new(&config, Some("tester".into())).unwrap();
    let loaded = reopened.resume().unwrap().unwrap();
    assert_eq!(loaded.workspace.base(), &base);
    assert_eq!(loaded.workspace.review().counts().yes, 2);
    assert_eq!(loaded.workspace.collection().len(), 1);
    assert_eq!(loaded.workspace.review().entries()[0].row.unit, "u250");
    drop(reopened);
    assert!(
        import_book(&config, &args)
            .unwrap_err()
            .to_string()
            .contains("retained workspace changed")
    );
    export_book(&config, &book).unwrap();
    args.save = false;
    args.yes = true;
    import_book(&config, &args).unwrap();
    let active = load(&config).unwrap();
    assert_eq!(sources(&active).len(), 1);
    mapping_commit::verify_active(&crate::state::store(&config)).unwrap();
}
#[test]
fn excel_old_stored_base_is_refused_even_when_retained_file_is_unchanged() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    draft.select_filtered(&ReviewFilter::default());
    draft.answer_selected(MappingStatus::Confirmed);
    backend.save(&draft).unwrap();
    let path = backend.path.clone();
    drop(backend);
    let book = dir.path().join("workspace.xlsx");
    export_book(&config, &book).unwrap();
    let before = std::fs::read(&path).unwrap();
    let backend = Backend::new(&config, Some("other".into())).unwrap();
    let (collection, serialized, revision) = backend.candidate(&draft).unwrap();
    let channels = load(&config).unwrap();
    let change = serialized.change(
        ActorId::new("other").unwrap(),
        crate::log_view::now(),
        "other".into(),
    );
    let store = crate::state::store(&config);
    mapping_commit::commit_inner(
        &store,
        &serialized.mapping,
        None,
        &channels.edge_id(None).unwrap(),
        change,
        &revision.base.mapping.base_digest,
        Some(mapping_commit::CollectionCommit {
            config: &config,
            expected: &revision.base.collection_digest,
            bytes: &collection,
        }),
    )
    .unwrap();
    drop(backend);
    let args = crate::cli::WorkspaceBookImportArgs {
        file: book,
        save: false,
        yes: true,
        by: None,
    };
    assert!(import_book(&config, &args).is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
    mapping_commit::verify_active(&store).unwrap();
}

#[test]
fn equipment_patterns_persist_without_source_identity_and_refuse_overwrite_or_corruption() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    let key = SignalKey::of_row(&draft.review().entries()[0].row).unwrap();
    draft.answer_row(&key, MappingStatus::Confirmed).unwrap();
    backend.capture_template(&draft, &key, "tank-v1").unwrap();
    assert_eq!(backend.templates().unwrap(), vec!["tank-v1"]);
    assert!(backend.capture_template(&draft, &key, "tank-v1").is_err());
    let path = crate::state::dir(&config).join("equipment-templates.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("urn:line"));
    assert!(!text.contains("u200"));
    assert!(!text.contains("endpoint"));
    drop(backend);
    let reopened = Backend::new(&config, None).unwrap();
    assert_eq!(reopened.templates().unwrap(), vec!["tank-v1"]);
    std::fs::write(path, "not json").unwrap();
    assert!(reopened.templates().is_err());
}

#[test]
fn changed_publisher_config_can_be_reviewed_without_bypassing_run_or_stale_draft_guards() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    draft.select_filtered(&ReviewFilter::default());
    draft.collect_selected(true);
    draft.answer_selected(MappingStatus::Confirmed);
    backend.apply(&draft).unwrap();
    let draft_path = backend.path.clone();
    drop(backend);
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("{text}\n[kokonoe]\nenabled = true\npublish_unmapped = false\nsparkplug_group = \"plant\"\nsparkplug_edge_node = \"test-edge\"\n[[kokonoe.broker]]\nhost = \"127.0.0.1\"\nport = 18830\n")).unwrap();
    assert!(
        load(&config)
            .unwrap_err()
            .to_string()
            .contains("configuration changed")
    );
    let mut reopened = Backend::new(&config, Some("tester".into())).unwrap();
    assert!(reopened.resume().is_err());
    let backup = draft_path.with_extension("before-config.json");
    std::fs::rename(&draft_path, &backup).unwrap();
    drop(reopened);
    let mut fresh = Backend::new(&config, Some("tester".into())).unwrap();
    assert!(fresh.resume().unwrap().is_none());
    let reviewed = discover_fixture(&config, &mut fresh, None, &report());
    assert_eq!(reviewed.review().counts().yes, 2);
    assert_eq!(reviewed.collection().len(), 2);
    assert!(fresh.preview(&reviewed).unwrap().contains("Mapping: 2 Yes"));
    assert!(load(&config).is_err());
    fresh.apply(&reviewed).unwrap();
    assert_eq!(sources(&load(&config).unwrap()).len(), 2);
    assert!(backup.exists());
}

#[test]
fn multi_field_plan_persists_through_the_existing_combined_writer_and_keeps_approvals() {
    use kyubi_core::mapping_workspace::{FieldEdit, SharedChange};
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, Some("tester".into())).unwrap();
    let mut draft = discover_fixture(&config, &mut backend, None, &report());
    draft.select_filtered(&ReviewFilter::default());
    draft.collect_selected(true);
    draft.answer_selected(MappingStatus::Confirmed);
    let approval_before = kyubi_core::mapping_review::approval_counts(draft.review());
    let plan = draft
        .preview_shared_edits(vec![
            SharedChange {
                field: SharedField::Site,
                edit: FieldEdit::Keep,
            },
            SharedChange {
                field: SharedField::Area,
                edit: FieldEdit::Set("simulation".into()),
            },
            SharedChange {
                field: SharedField::ProcessUnit,
                edit: FieldEdit::Set("basic".into()),
            },
            SharedChange {
                field: SharedField::Equipment,
                edit: FieldEdit::Set("opc-simulator".into()),
            },
            SharedChange {
                field: SharedField::EquipmentClass,
                edit: FieldEdit::Clear,
            },
        ])
        .unwrap();
    draft.accept_shared_edits(&plan).unwrap();
    assert_eq!(
        kyubi_core::mapping_review::approval_counts(draft.review()),
        approval_before
    );
    assert_eq!(draft.review().counts().yes, 2);
    assert_eq!(draft.collection().len(), 2);
    backend.save(&draft).unwrap();
    let resumed = backend.resume().unwrap().unwrap();
    assert_eq!(
        resumed.workspace.review().entries()[0].row.equipment,
        "opc-simulator"
    );
    let expected_approval = crate::mapping_review::serialize(resumed.workspace.review(), None)
        .unwrap()
        .approved;
    backend.apply(&resumed.workspace).unwrap();
    let store = crate::state::store(&config);
    let path = mapping_bundle::current(&store).unwrap().mapping;
    let rows = kyubi_mapping_csv::read_mapping(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.area == "simulation"
        && row.unit == "basic"
        && row.equipment == "opc-simulator"
        && row.equipment_class.is_empty()
        && row.status == "confirmed"));
    let history = crate::mapping_history::last(&crate::mapping_history::dir_beside(&store))
        .unwrap()
        .unwrap();
    assert_eq!(history.approved, expected_approval);
}

#[test]
fn settings_worker_reviews_saves_reopens_and_rejects_stale_edits() {
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, Some("settings-test".into())).unwrap();
    fn wait(backend: &mut Backend) -> Result<kyubi_core::configuration::SettingsView, String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(result) = backend.poll_settings() {
                return result;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    backend.start_settings(None).unwrap();
    assert!(backend.setup_action_busy());
    let initial = wait(&mut backend).unwrap();
    let edit = kyubi_core::configuration::SettingsEdit {
        expected: initial.revision,
        name: "ui.freshness_ms".into(),
        value: 750,
    };
    backend.start_settings(Some(edit.clone())).unwrap();
    assert!(backend.start_settings(Some(edit.clone())).is_err());
    let saved = wait(&mut backend).unwrap();
    assert_ne!(saved.revision, initial.revision);
    assert_eq!(
        saved
            .fields
            .iter()
            .find(|f| f.name == "ui.freshness_ms")
            .unwrap()
            .value,
        750
    );
    backend.start_settings(Some(edit)).unwrap();
    assert!(
        wait(&mut backend)
            .unwrap_err()
            .contains("Configuration changed")
    );
    drop(backend);
    let reopened = Backend::new(&config, None).unwrap();
    assert_eq!(reopened.policy.ui.freshness_ms.get(), 750);
    assert_eq!(std::fs::read(&config).unwrap(), original);
}

#[test]
fn browse_settings_invalidate_test_evidence_and_retain_historical_proposals() {
    let (dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let schema = backend.setup_adapters().unwrap().remove(0);
    let mut setup = schema.initial_draft().unwrap();
    setup.values.insert("id".into(), "browse-options".into());
    setup
        .values
        .insert("endpoint".into(), "opc.tcp://localhost".into());
    setup
        .values
        .insert("trust_directory".into(), dir.path().display().to_string());
    setup.values.insert("browse_max_nodes".into(), "17".into());
    let original = opcua_setup_draft(&config, &setup).unwrap();
    backend.verified_connection = Some(original.clone());
    backend.save_connection_proposal(&original).unwrap();
    let proposal = backend.saved_connection.as_ref().unwrap().1.clone();
    let decoded = read_connection_proposal(&config, &proposal).unwrap();
    assert_eq!(decoded.browse.unwrap().max_nodes.get(), 17);
    setup.values.insert("browse_max_nodes".into(), "19".into());
    let changed = opcua_setup_draft(&config, &setup).unwrap();
    assert!(backend.save_connection_proposal(&changed).is_err());
    setup
        .values
        .insert("browse_root".into(), "invalid-private-marker".into());
    let error = opcua_setup_draft(&config, &setup).unwrap_err();
    assert!(!error.contains("private-marker"));

    let text = std::fs::read_to_string(proposal).unwrap();
    let mut old: toml::Value = toml::from_str(&text).unwrap();
    old["opcua"]["device"][0]
        .as_table_mut()
        .unwrap()
        .retain(|key, _| matches!(key, "id" | "endpoint" | "pki_dir" | "security"));
    let old = toml::to_string(&old).unwrap();
    let path = crate::state::dir(&config)
        .join(CONNECTION_PROPOSALS)
        .join(format!(
            "{}.toml",
            mapping_commit::digest_of(old.as_bytes())
        ));
    std::fs::write(&path, &old).unwrap();
    assert!(
        read_connection_proposal(&config, &path)
            .unwrap()
            .browse
            .is_none()
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), old);

    let old = r#"{"id":"legacy","endpoint":"opc.tcp://localhost","pki_dir":"/fixture"}"#;
    let decoded: OpcUaConnection = serde_json::from_str(old).unwrap();
    assert!(decoded.browse.is_none());
    assert_eq!(serde_json::to_string(&decoded).unwrap(), old);
}

#[test]
fn a_small_descriptor_budget_does_not_disable_the_settings_editor() {
    let (_dir, config) = fixture();
    let initial = crate::settings::load(&config).unwrap();
    crate::settings::update(
        &config,
        initial.revision,
        "runtime.runtime_input_max_bytes",
        32768,
        None,
    )
    .unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    assert!(backend.setup_adapters().is_err());
    backend.start_settings(None).unwrap();
    let result = backend
        .settings_worker
        .take()
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(result.is_ok());
}

#[test]
fn source_settings_reuse_revision_review_and_keep_identity_selection_and_other_channels() {
    // Persistence proof; the explicit live regression supplies real test evidence.
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let mut backend = Backend::new(&config, Some("source-settings-test".into())).unwrap();
    let before = backend.collection.clone();
    let source = SignalKey {
        device: DeviceId::new("plc").unwrap(),
        address: ChannelAddress::new("nsu=urn:line;s=A").unwrap(),
    };
    let mut editor = backend.edit_source_settings(&source).unwrap();
    assert_eq!(editor.draft.values["sampling_interval_ms"], "100");
    assert_eq!(editor.draft.values["queue_size"], "40");
    assert!(
        editor
            .context
            .details
            .iter()
            .any(|(_, value)| value == source.address.as_str())
    );
    editor
        .draft
        .values
        .insert("sampling_interval_ms".into(), "250".into());
    editor.draft.values.insert("queue_size".into(), "17".into());
    assert!(backend.review_setup(&editor.draft).is_err());
    backend.editing_settings.as_mut().unwrap().tested = Some(editor.draft.clone());
    let review = backend.review_setup(&editor.draft).unwrap();
    assert!(
        review
            .report
            .details
            .iter()
            .any(|(_, value)| value.contains("100 → 250 ms"))
    );
    let (candidate, _, _) = settings_candidate(
        &config,
        backend.editing_settings.as_ref().unwrap(),
        &editor.draft,
    )
    .unwrap();
    let after = decode(&candidate.collection).unwrap();
    let details = settings_change_details(&config, &before, &after).unwrap();
    assert!(
        details
            .iter()
            .any(|(target, detail)| target.contains(source.address.as_str())
                && detail.contains("40 → 17 values/channel"))
    );
    let mut forged = editor.draft.clone();
    forged
        .values
        .insert("node".into(), "nsu=urn:line;s=B".into());
    assert!(
        settings_candidate(&config, backend.editing_settings.as_ref().unwrap(), &forged).is_err()
    );
    assert!(backend.confirm_setup(&editor.draft, "wrong").is_err());
    backend
        .confirm_setup(&editor.draft, &review.digest)
        .unwrap();
    let after = load(&config).unwrap();
    assert_eq!(
        after.opcua.devices[0].channels[0].sampling_interval,
        Duration::from_millis(250)
    );
    assert_eq!(after.opcua.devices[0].channels[0].queue_size.get(), 17);
    assert_eq!(
        backend.collection.devices[0].channels[0].node,
        before.devices[0].channels[0].node
    );
    assert_eq!(
        backend.collection.devices[0].channels[0].encoding,
        before.devices[0].channels[0].encoding
    );
    assert_eq!(
        backend.collection.devices[0].channels[0].enabled,
        before.devices[0].channels[0].enabled
    );
    assert_eq!(std::fs::read(&config).unwrap(), original);
    drop(backend);
    let mut reopened = Backend::new(&config, None).unwrap();
    let mut editor = reopened.edit_source_settings(&source).unwrap();
    assert_eq!(editor.draft.values["queue_size"], "17");
    editor
        .draft
        .values
        .insert("sampling_interval_ms".into(), String::new());
    editor
        .draft
        .values
        .insert("queue_size".into(), String::new());
    reopened.editing_settings.as_mut().unwrap().tested = Some(editor.draft.clone());
    let review = reopened.review_setup(&editor.draft).unwrap();
    reopened
        .confirm_setup(&editor.draft, &review.digest)
        .unwrap();
    let inherited = load(&config).unwrap();
    assert_eq!(
        inherited.opcua.devices[0].channels[0].sampling_interval,
        inherited.opcua.devices[0].publishing_interval
    );
    assert_eq!(
        inherited.opcua.devices[0].channels[0].queue_size_origin,
        kyubi_connectors::opcua::QueueSizeOrigin::DeadSession
    );
}

#[test]
fn source_settings_reject_unknown_targets_stale_configuration_and_invalid_or_unmodified_values() {
    let (_dir, config) = fixture();
    let mut backend = Backend::new(&config, None).unwrap();
    let source = SignalKey {
        device: DeviceId::new("plc").unwrap(),
        address: ChannelAddress::new("nsu=urn:line;s=A").unwrap(),
    };
    let mut absent = source.clone();
    absent.address = ChannelAddress::new("nsu=urn:line;s=absent").unwrap();
    assert!(backend.edit_source_settings(&absent).is_err());
    let mut editor = backend.edit_source_settings(&source).unwrap();
    assert!(
        settings_candidate(
            &config,
            backend.editing_settings.as_ref().unwrap(),
            &editor.draft
        )
        .is_err()
    );
    editor.draft.values.insert("queue_size".into(), "0".into());
    assert!(backend.start_setup_test(&editor.draft).is_err());
    assert!(backend.editing_settings.as_ref().unwrap().tested.is_none());
    editor.draft.values.insert("queue_size".into(), "17".into());
    let mut bytes = std::fs::read(&config).unwrap();
    bytes.push(b'\n');
    std::fs::write(&config, &bytes).unwrap();
    assert!(backend.start_setup_test(&editor.draft).is_err());
    assert!(
        mapping_bundle::read_collection(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
}

#[test]
fn disabled_source_settings_stay_in_catalog_without_enabling_collection() {
    let (_dir, config) = fixture();
    let store = crate::state::store(&config);
    let mut collection = capture(&config, &store).unwrap();
    collection.devices[0].channels[0].enabled = false;
    let disabled =
        connection_change(&config, &store, collection, None, "disable fixture".into()).unwrap();
    let digest = disabled.digest.clone();
    commit_connection_change(&config, disabled, &digest, Some("fixture")).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let source = SignalKey {
        device: DeviceId::new("plc").unwrap(),
        address: ChannelAddress::new("nsu=urn:line;s=A").unwrap(),
    };
    let mut editor = backend.edit_source_settings(&source).unwrap();
    assert!(
        editor
            .context
            .details
            .iter()
            .any(|(_, detail)| detail.contains("Disabled"))
    );
    editor
        .draft
        .values
        .insert("sampling_interval_ms".into(), "250".into());
    editor.draft.values.insert("queue_size".into(), "17".into());
    backend.editing_settings.as_mut().unwrap().tested = Some(editor.draft.clone());
    let reviewed = backend.review_setup(&editor.draft).unwrap();
    backend
        .confirm_setup(&editor.draft, &reviewed.digest)
        .unwrap();
    let stored = capture(&config, &store).unwrap();
    assert!(!stored.devices[0].channels[0].enabled);
    assert_eq!(
        stored.devices[0].channels[0].sampling_interval_ms,
        Some(250)
    );
    assert_eq!(stored.devices[0].channels[0].queue_size, Some(17));
    assert!(load(&config).unwrap().opcua.devices[0].channels.is_empty());
}

#[test]
fn live_source_settings_use_normal_f1_review_then_collect_and_seal() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let Some(config) = std::env::var_os("KYUBI_TEST_SOURCE_SETTINGS_CONFIG") else {
        return;
    };
    let config = PathBuf::from(config);
    let before = std::fs::read(&config).unwrap();
    let active = load(&config).unwrap();
    let edge = active.edge_id(None).unwrap();
    assert_eq!(
        edge.as_str(),
        "existing-settings-check",
        "owned disposable fixture only"
    );
    let target = SignalKey::of(
        &active.opcua.devices[0].channels[0].source_channel(&active.opcua.devices[0].id),
    );
    let backend = Backend::new(&config, Some("source-live-test".into())).unwrap();
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    if shell.configure.draft.is_none() {
        shell.key(key(KeyCode::Enter));
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while shell.configure.busy {
            shell.tick();
            assert!(
                std::time::Instant::now() < deadline,
                "metadata discovery timed out"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(
        shell.configure.draft.is_some(),
        "{}",
        shell.configure.message
    );
    if shell.configure.dirty {
        shell.key(key(KeyCode::Char('s')));
        shell.key(key(KeyCode::Char('a')));
        assert!(
            matches!(
                shell.configure.screen,
                kyubi_tui::workspace::Screen::Apply { .. }
            ),
            "{}",
            shell.configure.message
        );
        shell.key(key(KeyCode::Char('y')));
        assert!(!shell.configure.dirty, "{}", shell.configure.message);
    }
    if shell.configure.connection_focus {
        shell.key(key(KeyCode::Tab));
    }
    // Select by stable identity through the normal keyboard cursor, not display order.
    let limit = shell.configure.view().len();
    for _ in 0..limit {
        if shell.configure.current_key().as_ref() == Some(&target) {
            break;
        }
        shell.key(key(KeyCode::Down));
    }
    assert_eq!(shell.configure.current_key().as_ref(), Some(&target));
    shell.key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Setup(_)
    ));
    let active = load(&config).unwrap();
    let requested = active.opcua.devices[0].channels[0]
        .sampling_interval
        .as_millis()
        .to_string();
    for _ in requested.chars() {
        shell.key(key(KeyCode::Backspace));
    }
    shell.key(key(KeyCode::Char('0')));
    shell.key(key(KeyCode::Tab));
    for _ in active.opcua.devices[0].channels[0]
        .queue_size
        .to_string()
        .chars()
    {
        shell.key(key(KeyCode::Backspace));
    }
    shell.key(key(KeyCode::Char('7')));
    shell.key(key(KeyCode::Enter));
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        shell.tick();
        if matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.ready_for_review())
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "source settings test failed: {}",
            shell.configure.message
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    shell.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(
        matches!(&shell.configure.screen, kyubi_tui::workspace::Screen::Setup(form) if form.reviewing())
    );
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
    assert!(!shell.configure.connection_focus);
    assert_eq!(shell.configure.current_key().as_ref(), Some(&target));
    drop(shell);
    let active = load(&config).unwrap();
    let device = active.opcua.devices[0].clone();
    assert_eq!(device.channels.len(), 1);
    assert_eq!(device.channels[0].sampling_interval, Duration::ZERO);
    assert_eq!(device.channels[0].queue_size.get(), 7);
    assert_eq!(
        SignalKey::of(&device.channels[0].source_channel(&device.id)),
        target
    );
    assert_eq!(std::fs::read(&config).unwrap(), before);
    let mut reopened = Backend::new(&config, None).unwrap();
    assert!(reopened.resume().unwrap().unwrap().saved);
    let editor = reopened.edit_source_settings(&target).unwrap();
    assert_eq!(editor.draft.values["sampling_interval_ms"], "0");
    assert_eq!(editor.draft.values["queue_size"], "7");
    drop(reopened);
    collect_settings_device(device, edge);
}

#[test]
fn retained_pre_batch_component_override_reopens_without_rewriting_it() {
    let (_dir, config) = fixture();
    let owner = kyubi_mqtt::MqttSettingsOwner;
    use kyubi_core::connection_setup::ConfigurationSettingsOwner as _;
    let mut old = owner.read("[kokonoe.tuning]\nwindow=7\npoll_ms=13\n").unwrap();
    old.values.remove("view_rebuild_records");
    let old_bytes = serde_json::to_vec(&old).unwrap();
    let mut collection = capture(&config, &crate::state::store(&config)).unwrap();
    collection.component_settings.push(old);
    let document = connection_document(&config_text(&config).unwrap(), &collection).unwrap();
    let restored = kyubi_mqtt::MqttSettings::from_document(&document).unwrap();
    assert_eq!(restored.view_rebuild_records, 1024);
    assert_eq!(restored.window, 7);
    assert_eq!(restored.poll_ms, 13);
    assert_eq!(
        serde_json::to_vec(&collection.component_settings[0]).unwrap(),
        old_bytes
    );
}

#[test]
fn ingress_limits_use_the_same_f1_component_editor_and_reopen() {
    check_component_f1_field("kyubi-json-ingress-native", "header_max_bytes", "256");
    check_component_f1_field("kyubi-json-ingress-native", "max_sources", "1");
    check_component_f1_field("kyubi-json-ingress-native", "body_max_bytes", "1024");
    check_component_f1_field("kyubi-json-ingress-native", "secret_ref_max_bytes", "64");
}

#[test]
fn write_settings_use_normal_f1_component_review_and_reopen() {
    check_component_f1_field("kyubi-opcua-write-native", "disconnect_timeout_ms", "7");
    check_component_f1_field(
        "kyubi-opcua-write-native",
        "sdk_max_incoming_chunk_size",
        "24576",
    );
}

#[test]
fn inspection_settings_use_normal_shell_keys_save_reopen_and_stale_refusal() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let initial = crate::settings::load(&config).unwrap();
    let view = crate::settings::view(initial.clone()).unwrap();
    let index = view
        .fields
        .iter()
        .position(|f| f.name == "inspection.page_records")
        .unwrap();
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let make_shell = || {
        kyubi_tui::shell::Shell::new(
            Box::new(Backend::new(&config, Some("inspection-ui-test".into())).unwrap()),
            kyubi_tui::theme::Theme::new(false, true),
        )
    };
    let wait = |shell: &mut kyubi_tui::shell::Shell, expected: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            shell.tick();
            if format!("{:?}", shell.configure.screen).contains(expected) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "settings event loop did not reach {expected}: {:?}",
                shell.configure.screen
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let mut shell = make_shell();
    shell.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    wait(&mut shell, "Desired settings loaded");
    for _ in 0..index {
        shell.key(key(KeyCode::Down));
    }
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('3')));
    shell.key(key(KeyCode::Enter));
    shell.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    wait(&mut shell, "Desired settings saved");
    let saved = crate::settings::load(&config).unwrap();
    assert_eq!(saved.policy.inspection.page_records.get(), 3);
    assert_eq!(saved.parent, Some(initial.revision));
    shell.key(key(KeyCode::Esc));
    drop(shell);
    let mut reopened = make_shell();
    reopened.key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL));
    wait(&mut reopened, "Desired settings loaded");
    assert!(format!("{:?}", reopened.configure.screen).contains("inspection.page_records"));
    for _ in 0..index {
        reopened.key(key(KeyCode::Down));
    }
    reopened.key(key(KeyCode::Enter));
    reopened.key(key(KeyCode::Char('4')));
    reopened.key(key(KeyCode::Enter));
    crate::settings::update(
        &config,
        saved.revision,
        "inspection.page_records",
        5,
        Some("other-editor"),
    )
    .unwrap();
    reopened.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    wait(&mut reopened, "Not saved");
    assert_eq!(
        crate::settings::load(&config)
            .unwrap()
            .policy
            .inspection
            .page_records
            .get(),
        5
    );
    assert_eq!(std::fs::read(&config).unwrap(), original);
}

#[test]
fn setup_navigation_preserves_actual_backend_identity_and_entered_settings() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use kyubi_tui::{shell::Shell, theme::Theme, workspace::Screen};
    let (_dir, config) = fixture();
    let original = std::fs::read(&config).unwrap();
    let backend = Backend::new(&config, Some("setup-navigation-test".into())).unwrap();
    let mut candidate = backend
        .setup_adapters()
        .unwrap()
        .remove(0)
        .initial_draft()
        .unwrap();
    candidate
        .values
        .insert("id".into(), "navigation-demo".into());
    candidate
        .values
        .insert("endpoint".into(), "opc.tcp://127.0.0.1:9".into());
    let native = opcua_setup_draft(&config, &candidate).unwrap();
    let identity = Path::new(&native.trust_directory).join("own/cert.der");
    assert!(!identity.exists());
    let mut shell = Shell::new(Box::new(backend), Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let ctrl = |ch| KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL);
    // Real Shell/controller/backend path; terminal rendering has separate TUI coverage.
    let render = |shell: &mut Shell| format!("{:?}", shell.configure.screen);
    shell.key(key(KeyCode::BackTab));
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Enter));
    for ch in "navigation-demo".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Tab));
    for ch in "opc.tcp://127.0.0.1:9".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(ctrl('p'));
    shell.key(key(KeyCode::Down));
    shell.key(key(KeyCode::Enter));
    assert!(render(&mut shell).contains("Test connection first"));
    assert!(!identity.exists(), "review must not create identity");
    shell.key(ctrl('p'));
    shell.key(key(KeyCode::Enter));
    assert!(render(&mut shell).contains("Prepare or show client identity"));
    shell.key(key(KeyCode::Esc)); // review -> preparation
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Char('y')));
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        shell.tick();
        if render(&mut shell).contains("Local preparation completed") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            render(&mut shell)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let certificate = std::fs::read(&identity).unwrap();
    shell.key(key(KeyCode::Esc)); // report -> preparation
    shell.key(key(KeyCode::Esc)); // preparation -> form
    let form = render(&mut shell);
    assert!(form.contains("navigation-demo"), "{form}");
    assert!(form.contains("opc.tcp://127.0.0.1:9"));
    shell.key(key(KeyCode::Esc)); // form -> chooser, retain inputs
    shell.key(key(KeyCode::Enter));
    // SetupDraft Debug deliberately redacts values. Verify via the real public
    // identity-review output, which binds these exact retained settings.
    shell.key(ctrl('p'));
    shell.key(key(KeyCode::Enter));
    let form = render(&mut shell);
    assert!(form.contains("navigation-demo"), "{form}");
    assert!(form.contains("opc.tcp://127.0.0.1:9"));
    shell.key(key(KeyCode::Esc)); // review -> preparation
    shell.key(key(KeyCode::Esc)); // preparation -> form
    shell.key(ctrl('r'));
    assert!(render(&mut shell).contains("Test these exact settings"));
    shell.key(ctrl('x'));
    shell.key(key(KeyCode::Esc));
    shell.key(ctrl('p'));
    shell.key(key(KeyCode::Enter));
    assert!(render(&mut shell).contains("navigation-demo"));
    shell.key(key(KeyCode::Esc));
    shell.key(key(KeyCode::Esc));
    shell.key(ctrl('x'));
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(shell.configure.screen, Screen::Review));
    assert_eq!(std::fs::read(identity).unwrap(), certificate);
    assert_eq!(std::fs::read(&config).unwrap(), original);
    assert!(
        mapping_bundle::current_name(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
    drop(shell);
    let reopened = Backend::new(&config, None).unwrap();
    assert_eq!(
        reopened.connections().len(),
        1,
        "no connection was activated"
    );
}

#[test]
fn component_resume_keeps_original_revision_and_rejects_same_value_config_change() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (_dir, config) = fixture();
    let original = std::fs::read_to_string(&config).unwrap();
    let mut backend = Backend::new(&config, None).unwrap();
    let owners = backend.component_settings().unwrap();
    let index = owners
        .iter()
        .position(|owner| owner.id == "kyubi-json-ingress-native")
        .unwrap();
    let editor = backend.edit_component_settings(&owners[index].id).unwrap();
    let field = owners[index]
        .fields
        .iter()
        .position(|field| field.id == "header_max_bytes")
        .unwrap();
    let mut shell =
        kyubi_tui::shell::Shell::new(Box::new(backend), kyubi_tui::theme::Theme::new(false, true));
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    shell.key(key(KeyCode::Char('P')));
    for _ in 0..index {
        shell.key(key(KeyCode::Down));
    }
    shell.key(key(KeyCode::Enter));
    for _ in 0..field {
        shell.key(key(KeyCode::Tab));
    }
    for _ in editor.draft.values["header_max_bytes"].chars() {
        shell.key(key(KeyCode::Backspace));
    }
    for ch in "256".chars() {
        shell.key(key(KeyCode::Char(ch)));
    }
    shell.key(key(KeyCode::Esc)); // keep original backend revision; no rebase
    shell.key(key(KeyCode::Down));
    shell.key(key(KeyCode::Enter));
    assert!(format!("{:?}", shell.configure.screen).contains("Another settings owner"));
    shell.key(key(KeyCode::Up));
    shell.key(key(KeyCode::Enter));
    assert!(!format!("{:?}", shell.configure.screen).contains("Another settings owner"));
    shell.key(key(KeyCode::Esc));
    std::fs::write(
        &config,
        format!("{original}\n# same settings, different configuration bytes\n"),
    )
    .unwrap();
    shell.key(key(KeyCode::Enter));
    shell.key(key(KeyCode::Enter));
    assert!(format!("{:?}", shell.configure.screen).contains("Connection configuration changed"));
    assert!(
        mapping_bundle::current_name(&crate::state::store(&config))
            .unwrap()
            .is_none()
    );
    shell.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
    shell.key(key(KeyCode::Char('y')));
    assert!(matches!(
        shell.configure.screen,
        kyubi_tui::workspace::Screen::Review
    ));
}
