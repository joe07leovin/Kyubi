//! `--color` and `NO_COLOR`: styled output only when asked for or on a terminal, never in `--json`.
//! Each test runs the binary in a folder of its own, with its own configuration and state.

// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;

/// Runs `selvedge <args>` in `dir`, which holds its own `channels.toml` and state.
fn selvedge(dir: &Path, no_color: bool, args: &[&str]) -> String {
    let config = dir.join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\n",
            dir.display().to_string()
        ),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_selvedge"));
    command
        .current_dir(dir)
        .arg("--config")
        .arg(&config)
        .args(args)
        .env_remove("NO_COLOR");
    if no_color {
        command.env("NO_COLOR", "1");
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

const ESCAPE: &str = "\x1b[";

#[test]
fn colour_is_on_only_when_asked_for_and_marks_come_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let plain = selvedge(dir.path(), false, &["ontology", "show"]);
    assert!(!plain.contains(ESCAPE), "not a terminal: {plain}");
    assert!(!plain.contains('✔'), "{plain}");
    let always = selvedge(
        dir.path(),
        false,
        &["--color", "always", "ontology", "show"],
    );
    assert!(always.contains(ESCAPE), "{always}");
    let never = selvedge(dir.path(), false, &["--color", "never", "ontology", "show"]);
    assert_eq!(never, plain);
}

#[test]
fn no_color_wins_over_auto_but_not_over_always() {
    let dir = tempfile::tempdir().unwrap();
    let auto = selvedge(dir.path(), true, &["--color", "auto", "ontology", "show"]);
    assert!(!auto.contains(ESCAPE), "{auto}");
    let always = selvedge(dir.path(), true, &["--color", "always", "ontology", "show"]);
    assert!(always.contains(ESCAPE), "{always}");
}

#[test]
fn json_is_never_styled() {
    let dir = tempfile::tempdir().unwrap();
    for args in [["ontology", "show", "--json"], ["model", "show", "--json"]] {
        let mut all = vec!["--color", "always"];
        all.extend(args);
        let text = selvedge(dir.path(), false, &all);
        assert!(!text.contains(ESCAPE), "{args:?}: {text}");
        serde_json::from_str::<serde_json::Value>(&text).unwrap();
    }
}
