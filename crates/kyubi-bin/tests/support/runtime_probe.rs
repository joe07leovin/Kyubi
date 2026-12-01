#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixtures name their failures"
)]
//! One bounded installation policy for the CLI wire and real-process fixtures.
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn settings(directory: &Path, address: SocketAddr) -> PathBuf {
    let path = directory.join("probe.toml");
    std::fs::write(
        &path,
        format!(
            r#"bind = "{address}"
frame_bytes = 1024
deadline_ms = 2000
progress_ms = 5000
recovery_ms = 600000
connections = 1
storage_reserve_bytes = 1
"#
        ),
    )
    .unwrap();
    path
}

pub(super) fn command(path: &Path, kind: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kyubi"));
    command
        .args(["service", "probe", kind])
        .env("KYUBI_PROBE_SETTINGS", path)
        .env("KYUBI_PROBE_SETTINGS_BYTES", "8192");
    command
}
