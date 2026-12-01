//! CLI workspace selection is isolated from the user's registry and project data.
#![allow(clippy::unwrap_used)]
use std::path::Path;
use std::process::Command;
fn invoke(settings: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .env("XDG_CONFIG_HOME", settings)
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn selected_workspace_survives_directory_changes_and_explicit_config_overrides_it() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("demo");
    std::fs::create_dir(&project).unwrap();
    let config = project.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"demo\"\nstate_dir = {:?}\nlog_dir = {:?}\n",
            project.join("state"),
            project.join("raw")
        ),
    )
    .unwrap();
    let settings = dir.path().join("settings");
    let used = invoke(
        &settings,
        dir.path(),
        &["workspace", "use", project.to_str().unwrap()],
    );
    assert!(
        used.status.success(),
        "{}",
        String::from_utf8_lossy(&used.stderr)
    );
    assert!(!project.join("state").exists());
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let current = invoke(&settings, &other, &["workspace", "current"]);
    assert!(current.status.success());
    assert!(
        String::from_utf8_lossy(&current.stdout)
            .contains(config.canonicalize().unwrap().to_str().unwrap()),
        "{}",
        String::from_utf8_lossy(&current.stdout)
    );
    let active = invoke(&settings, &other, &["check"]);
    assert!(String::from_utf8_lossy(&active.stderr).contains("Workspace:"));
    assert!(!String::from_utf8_lossy(&active.stderr).contains("config/channels.toml"));
    let explicit = invoke(
        &settings,
        dir.path(),
        &["--config", "missing-explicit.toml", "check"],
    );
    assert!(!explicit.status.success());
    assert!(!String::from_utf8_lossy(&explicit.stderr).contains("Workspace:"));
    let forgot = invoke(&settings, dir.path(), &["workspace", "forget"]);
    assert!(forgot.status.success());
    assert!(config.exists());
    let current = invoke(&settings, dir.path(), &["workspace", "current"]);
    assert!(String::from_utf8_lossy(&current.stdout).contains("No workspace selected"));
}
#[test]
fn short_commands_expose_existing_save_and_apply_semantics() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["open", "--help"],
        vec!["export", "--help"],
        vec!["import", "--help"],
        vec!["check", "--help"],
    ] {
        assert!(invoke(dir.path(), dir.path(), &args).status.success());
    }
    let conflicting = invoke(
        dir.path(),
        dir.path(),
        &["import", "review.xlsx", "--save", "--yes"],
    );
    assert!(!conflicting.status.success());
}

#[test]
fn unavailable_component_cannot_be_used_as_configuration_authority() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    let base = format!(
        "[edge]\nid='component-file'\nstate_dir={:?}\n",
        dir.path().join("state")
    );
    std::fs::write(&config, &base).unwrap();
    let candidate = dir.path().join("candidate.toml");
    let output = invoke(
        dir.path(),
        dir.path(),
        &[
            "--config",
            config.to_str().unwrap(),
            "workspace",
            "settings",
            "export",
            "--owner",
            "uninstalled-delivery",
            "--out",
            candidate.to_str().unwrap(),
        ],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Settings owner is unavailable"));
    assert!(!candidate.exists());
    assert_eq!(std::fs::read_to_string(config).unwrap(), base);
}
#[test]
fn ingress_component_file_uses_shared_review_reopen_and_stale_protection() {
    check_component_file(
        "kyubi-json-ingress-native",
        &[
            ("max_sources", "64", "1"),
            ("header_max_bytes", "8192", "256"),
            ("body_max_bytes", "2100000", "1024"),
            ("secret_ref_max_bytes", "128", "64"),
        ],
        ("max_sources", "1", "0"),
        "8192 → 256 bytes",
    );
}
#[test]
fn site_changes_through_review_and_apply_without_editing_the_applied_file() {
    check_component_file(
        "kyubi-site",
        &[("site", "", "plant-one")],
        ("site", "plant-one", "Plant One"),
        "→ plant-one",
    );
}
fn check_component_file(
    owner: &str,
    updates: &[(&str, &str, &str)],
    invalid: (&str, &str, &str),
    expected_change: &str,
) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='component-file'\nstate_dir={:?}\nlog_dir={:?}\n",
            dir.path().join("state"),
            dir.path().join("raw")
        ),
    )
    .unwrap();
    let base = std::fs::read(&config).unwrap();
    let candidate = dir.path().join("candidate.toml");
    let run = |args: &[&str]| {
        let mut all = vec![
            "--config",
            config.to_str().unwrap(),
            "workspace",
            "settings",
        ];
        all.extend_from_slice(args);
        invoke(dir.path(), dir.path(), &all)
    };
    let out = run(&[
        "export",
        "--owner",
        owner,
        "--out",
        candidate.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut text = std::fs::read_to_string(&candidate).unwrap();
    for (key, before, after) in updates {
        text = text.replace(
            &format!("{key} = \"{before}\""),
            &format!("{key} = \"{after}\""),
        );
    }
    std::fs::write(&candidate, &text).unwrap();
    let out = run(&["apply", candidate.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let output = String::from_utf8(out.stdout).unwrap();
    let digest = output
        .lines()
        .find_map(|line| line.strip_prefix("Settings review: "))
        .unwrap();
    assert!(output.contains(expected_change));
    std::fs::write(&candidate, format!("{text}\n# exact bytes matter\n")).unwrap();
    let rejected = run(&["apply", candidate.to_str().unwrap(), "--confirm", digest]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("exact bytes"));
    std::fs::write(&candidate, &text).unwrap();
    let applied = run(&["apply", candidate.to_str().unwrap(), "--confirm", digest]);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let stale = run(&["apply", candidate.to_str().unwrap(), "--confirm", digest]);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("revision binding"));
    let reopened = dir.path().join("reopened.toml");
    assert!(
        run(&[
            "export",
            "--owner",
            owner,
            "--out",
            reopened.to_str().unwrap()
        ])
        .status
        .success()
    );
    let saved = std::fs::read_to_string(&reopened).unwrap();
    for (key, _, after) in updates {
        assert!(saved.contains(&format!("{key} = \"{after}\"")));
    }
    std::fs::write(
        &reopened,
        saved.replace(
            &format!("{} = \"{}\"", invalid.0, invalid.1),
            &format!("{} = \"{}\"", invalid.0, invalid.2),
        ),
    )
    .unwrap();
    assert!(!run(&["apply", reopened.to_str().unwrap()]).status.success());
    assert_eq!(std::fs::read(&config).unwrap(), base);
}

#[test]
fn inspection_policy_changes_actual_cli_opaque_preview_and_preserves_wal() {
    use kyubi_adapter_contract::configuration::ConfigurationRepository;
    use kyubi_core::*;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let raw = dir.path().join("raw");
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!("[edge]\nid=\"inspect-cli\"\nstate_dir={state:?}\nlog_dir={raw:?}\n"),
    )
    .unwrap();
    struct Quiet;
    impl AlarmSink for Quiet {
        fn raise(&self, _: Alarm) {}
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let cfg = kyubi_wal::WalConfig::builder(
            raw.clone(),
            LogId::raw(EdgeId::new("inspect-cli").unwrap()),
            kyubi_wal::LogMode::Sealing,
            std::sync::Arc::new(Quiet),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(cfg)
            .await
            .unwrap();
        let first = Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("fixture").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("nsu=urn:test;s=Opaque").unwrap(),
                encoding: PayloadEncoding::Bytes,
            },
            payload: Payload::from(vec![1, 2, 3, 4]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(1),
            t_mono: MonoNs::new(1),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        });
        let mut second = first.clone();
        if let Record::RawPayload(reading) = &mut second {
            reading.channel.address = ChannelAddress::new("i=1").unwrap();
        }
        writer.append(vec![first, second]).await.unwrap();
        writer.close().await.unwrap();
    });
    let invoke_cli = |args: &[&str]| {
        let mut all = vec!["--config", config.to_str().unwrap()];
        all.extend_from_slice(args);
        invoke(&dir.path().join("registry"), dir.path(), &all)
    };
    // The normal CLI creates/loads its existing settings authority.
    assert!(invoke_cli(&["settings", "show"]).status.success());
    let before = invoke_cli(&["verify"]);
    assert!(before.status.success());
    let baseline = invoke_cli(&["read"]);
    assert!(baseline.status.success());
    assert!(String::from_utf8_lossy(&baseline.stdout).contains("0x01020304"));
    let store = state.join("settings.db");
    // Locate the existing repository created by the real CLI; never create another authority.
    assert!(store.exists(), "normal settings path must remain explicit");
    let db = kyubi_config::Database::read(&store).unwrap();
    let old = db.snapshot().unwrap();
    drop(db);
    let revision = old.revision.to_string();
    let changed = invoke_cli(&[
        "settings",
        "set",
        "inspection.opaque_hex_preview_bytes",
        "2",
        "--expect",
        &revision,
        "--by",
        "inspection-cli-test",
    ]);
    assert!(
        changed.status.success(),
        "{}",
        String::from_utf8_lossy(&changed.stderr)
    );
    let output = invoke_cli(&["read"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("0x0102... (4 bytes)"));
    let revision = kyubi_config::Database::read(&store)
        .unwrap()
        .snapshot()
        .unwrap()
        .revision
        .to_string();
    assert!(
        invoke_cli(&[
            "settings",
            "set",
            "inspection.read_name_width",
            "2",
            "--expect",
            &revision,
            "--by",
            "inspection-cli-test"
        ])
        .status
        .success()
    );
    let aligned = invoke_cli(&["read"]);
    assert!(aligned.status.success());
    assert!(
        aligned.stdout.len() < output.stdout.len(),
        "short-name padding must consume the non-default width"
    );
    assert!(
        String::from_utf8_lossy(&aligned.stdout).contains("fixture/nsu=urn:test;s=Opaque"),
        "existing source display name is not truncated by the padding setting"
    );
    let after = invoke_cli(&["verify"]);
    assert!(after.status.success());
    assert_eq!(before.stdout, after.stdout);
}
