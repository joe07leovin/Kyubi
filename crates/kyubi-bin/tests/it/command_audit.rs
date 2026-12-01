//! Command records remain inspectable with existing read/verify CLI commands.
#![allow(clippy::unwrap_used)]
use kyubi_command_contract::testing as f;
use kyubi_core::LogStore;
use kyubi_core::testing::RecordingAlarms;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use std::process::Command;
use std::sync::Arc;
#[tokio::test]
async fn the_existing_cli_reads_and_verifies_the_separate_command_wal() {
    let dir = tempfile::tempdir().unwrap();
    let write = dir.path().join("write");
    let config = dir.path().join("channels.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"pbg-salts-edge01\"\nstate_dir = {:?}\nlog_dir = {:?}\n",
            dir.path().join("state"),
            dir.path().join("raw")
        ),
    )
    .unwrap();
    let cfg = WalConfig::builder(
        &write,
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
    wal.append(f::records()).await.unwrap();
    wal.close().await.unwrap();
    let read = Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .arg("--config")
        .arg(&config)
        .args(["read", "--log"])
        .arg(&write)
        .args(["--last", "10"])
        .output()
        .unwrap();
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let text = String::from_utf8(read.stdout).unwrap();
    assert!(text.contains("demo-0001 requested by consumer-a"), "{text}");
    assert!(text.contains("approved by operator-b"), "{text}");
    assert!(
        text.contains("demo-0002 rejected by gateway: KillSwitch"),
        "{text}"
    );
    let verified = Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .arg("--config")
        .arg(&config)
        .args(["verify", "--log"])
        .arg(&write)
        .output()
        .unwrap();
    assert!(
        verified.status.success(),
        "{}",
        String::from_utf8_lossy(&verified.stderr)
    );
}
