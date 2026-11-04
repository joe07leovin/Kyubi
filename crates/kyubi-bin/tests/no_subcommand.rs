//! The CLI never starts the pipeline without a subcommand.

// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

#[test]
fn no_subcommand_prints_help_and_exits_non_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_kyubi")).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.contains("Usage: kyubi "), "{help}");
    assert!(help.contains("mapping"), "{help}");
    assert!(output.stdout.is_empty());
}
