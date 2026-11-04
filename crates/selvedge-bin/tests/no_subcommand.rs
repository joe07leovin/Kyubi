//! `selvedge` without a subcommand prints the help and fails: it never starts the pipeline by accident.

// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

#[test]
fn no_subcommand_prints_help_and_exits_non_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_selvedge"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.contains("Usage"), "{help}");
    assert!(help.contains("mapping"), "{help}");
    assert!(output.stdout.is_empty());
}
