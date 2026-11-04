//! CLI workspace selection is isolated from the user's registry and project data.
#![allow(clippy::unwrap_used)]
use std::path::Path;
use std::process::Command;
fn invoke(settings: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_selvedge"))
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
