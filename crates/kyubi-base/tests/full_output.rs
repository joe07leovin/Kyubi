//! The crash of 2026-11-29 reproduced (hole 57): Kyubi's standard error on a full disk.
//!
//! The test runs itself again as a child whose standard error refuses every write with "no
//! space": `/dev/full` on Linux (no root needed), or a file on a filled small volume named by
//! `KYUBI_SMALL_VOLUME` elsewhere (macOS: an `hdiutil` image, no admin; Windows: a small VHD,
//! which needs an administrator; see crates/kyubi-fs/tests/it/small_volume.rs). Without either
//! the test says so and passes.
//!
//! - With Kyubi's output (`kyubi_base::output`) the child logs thousands of lines and ends well.
//! - The control, `tracing`'s plain standard-error writer as before the fix, must fail on the
//!   same output: it proves the output really refuses writes.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use std::io::Write as _;
use std::process::{Command, Stdio};

const MODE: &str = "KYUBI_FULL_OUTPUT_CHILD";

/// The child's work; does nothing in a normal test run.
#[test]
fn child() {
    match std::env::var(MODE).as_deref() {
        Ok("steady") => {
            let output = kyubi_base::output::Output::new(
                kyubi_base::output::Sink::stderr(),
                &kyubi_adapter_contract::configuration::LoggingPolicy::default(),
            );
            kyubi_base::output::install(output, true, false);
            for attempt in 0..5000u32 {
                tracing::error!(
                    attempt,
                    "cannot store 1024 records: disk full; trying again"
                );
            }
        }
        Ok("plain") => {
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .init();
            for attempt in 0..5000u32 {
                tracing::error!(
                    attempt,
                    "cannot store 1024 records: disk full; trying again"
                );
            }
        }
        _ => {}
    }
}

/// A standard error that refuses writes, or why there is none here.
fn full_output() -> Result<(std::fs::File, Option<tempfile::TempDir>), String> {
    if cfg!(target_os = "linux") {
        return std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .map(|f| (f, None))
            .map_err(|e| e.to_string());
    }
    let volume = std::env::var_os("KYUBI_SMALL_VOLUME")
        .ok_or("KYUBI_SMALL_VOLUME names no small volume to fill")?;
    let folder = tempfile::tempdir_in(volume).map_err(|e| e.to_string())?;
    let total = kyubi_fs::volume_bytes(folder.path())
        .map_err(|e| e.to_string())?
        .total;
    if total > 1 << 30 {
        return Err(format!(
            "{total} bytes is not a small volume; refusing to fill it"
        ));
    }
    // The output file exists before the volume is full: making one on a full volume may fail.
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.path().join("stderr.log"))
        .map_err(|e| e.to_string())?;
    let mut filler =
        std::fs::File::create(folder.path().join("filler")).map_err(|e| e.to_string())?;
    let chunk = vec![0u8; 64 * 1024];
    while filler
        .write_all(&chunk)
        .and_then(|()| filler.sync_data())
        .is_ok()
    {}
    // Whatever room is left below a whole chunk, take it too.
    while filler
        .write_all(&[0u8; 512])
        .and_then(|()| filler.sync_data())
        .is_ok()
    {}
    Ok((out, Some(folder)))
}

fn run_child(mode: &str, stderr: std::fs::File) -> std::process::ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--nocapture", "--test-threads=1"])
        .env(MODE, mode)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .status()
        .unwrap()
}

#[test]
fn a_full_disk_under_the_output_no_longer_stops_kyubi() {
    let (out, _volume) = match full_output() {
        Ok(found) => found,
        Err(why) => {
            eprintln!("skipped: {why}");
            return;
        }
    };
    let control = run_child("plain", out.try_clone().unwrap());
    assert!(
        !control.success(),
        "the control did not fail: the output is not refusing writes"
    );
    let steady = run_child("steady", out);
    assert!(
        steady.success(),
        "Kyubi's output failed on a full disk: {steady}"
    );
}
