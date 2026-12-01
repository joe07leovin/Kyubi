//! The real updater entry point refuses a stalled HTTPS source on every platform.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[test]
fn stalled_https_download_never_switches_the_installed_program_or_touches_site_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("program");
    std::fs::create_dir(&root).unwrap();
    let source = std::path::Path::new(env!("CARGO_BIN_EXE_kyubi"));
    let program = root.join(source.file_name().unwrap());
    std::fs::copy(source, &program).unwrap();
    let data = temp.path().join("site-data");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("sentinel"), b"retained evidence").unwrap();
    let config = temp.path().join("site.toml");
    std::fs::write(&config, "[edge]\nid='fixture'\n").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stopped = Arc::new(AtomicBool::new(false));
    let accepted = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    let seen = accepted.clone();
    let server = std::thread::spawn(move || {
        let mut held = None;
        while !stop.load(Ordering::Acquire) {
            if held.is_none()
                && let Ok((stream, _)) = listener.accept()
            {
                held = Some(stream);
                seen.store(true, Ordering::Release);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let mut settings: toml::Table =
        toml::from_str(include_str!("../../../kyubi-host/update.toml")).unwrap();
    settings["source"] = toml::Value::String(format!(
        "https://fixture-user:fixture-private-marker@{endpoint}/release"
    ));
    settings["fetch"]["connect_ms"] = toml::Value::Integer(50);
    settings["fetch"]["idle_ms"] = toml::Value::Integer(150);
    settings["fetch"]["total_ms"] = toml::Value::Integer(500);
    let cap = settings["program_bytes"].as_integer().unwrap() as u64;
    std::fs::write(
        root.join("update.toml"),
        toml::to_string(&settings).unwrap(),
    )
    .unwrap();
    let before = kyubi_security::release::hash_capped(&program, cap).unwrap();
    let mut child = Command::new(&program)
        .args(["update", "apply", "--config"])
        .arg(&config)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let mut watchdog = false;
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if started.elapsed() >= Duration::from_secs(3) {
            watchdog = true;
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    stopped.store(true, Ordering::Release);
    server.join().unwrap();
    let output = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !watchdog,
        "updater exceeded the external fixture watchdog: {text}"
    );
    assert!(
        accepted.load(Ordering::Acquire),
        "fixture never received the TLS connection"
    );
    assert!(!output.status.success(), "stalled source was accepted");
    assert!(
        text.contains("timed out") || text.contains("time budget exceeded"),
        "{text}"
    );
    assert!(
        !text.contains("fixture-private-marker"),
        "update error exposed URL credentials"
    );
    assert_eq!(
        kyubi_security::release::hash_capped(&program, cap).unwrap(),
        before
    );
    assert_eq!(
        std::fs::read(data.join("sentinel")).unwrap(),
        b"retained evidence"
    );
    assert!(!root.join("versions").exists());
    assert!(!root.join("update").join("state.json").exists());
}
