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
fn component_settings_file_review_binds_exact_bytes_and_rejects_stale_or_invalid_updates() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid='component-file'\nstate_dir={:?}\nlog_dir={:?}\n[opcua]\ndevice=[]\n",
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
        "kyubi-mqtt-native",
        "--out",
        candidate.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&candidate)
        .unwrap()
        .replace("poll_ms = \"200\"", "poll_ms = \"73\"")
        .replace(
            "view_rebuild_records = \"1024\"",
            "view_rebuild_records = \"2\"",
        );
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
    assert!(output.contains("200 → 73 ms"));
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
            "kyubi-mqtt-native",
            "--out",
            reopened.to_str().unwrap()
        ])
        .status
        .success()
    );
    let saved = std::fs::read_to_string(&reopened).unwrap();
    assert!(saved.contains("poll_ms = \"73\""));
    assert!(saved.contains("view_rebuild_records = \"2\""));
    std::fs::write(
        &reopened,
        saved.replace("ack_capacity = \"256\"", "ack_capacity = \"1\""),
    )
    .unwrap();
    assert!(!run(&["apply", reopened.to_str().unwrap()]).status.success());
    assert_eq!(std::fs::read(&config).unwrap(), base);
}
