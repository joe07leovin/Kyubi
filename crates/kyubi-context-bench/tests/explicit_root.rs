//! The real command refuses a hidden checkout default and uses the explicitly selected input.
#![allow(clippy::unwrap_used)]
use std::process::Command;

#[test]
fn missing_root_refuses_before_reading_and_an_explicit_root_is_used() {
    let fixture = tempfile::tempdir().unwrap();
    let set = fixture.path().join("absent-set");
    let missing = Command::new(env!("CARGO_BIN_EXE_kyubi-context-bench"))
        .args(["score", "--set"])
        .arg(&set)
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let reason = String::from_utf8_lossy(&missing.stderr);
    assert!(reason.contains("--root"), "{reason}");
    let selected = fixture.path().join("selected-inputs");
    std::fs::create_dir(&selected).unwrap();
    let explicit = Command::new(env!("CARGO_BIN_EXE_kyubi-context-bench"))
        .arg("--root")
        .arg(&selected)
        .args(["score", "--set"])
        .arg(&set)
        .output()
        .unwrap();
    assert!(!explicit.status.success());
    let reason = String::from_utf8_lossy(&explicit.stderr);
    let selected_text = selected.display().to_string();
    assert!(reason.contains(selected_text.as_str()), "{reason}");
}
