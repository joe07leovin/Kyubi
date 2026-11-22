//! The ClamAV scan package against a stand-in clamd on loopback (zVERSION and zINSTREAM): the
//! EICAR test file is flagged, an ordinary file is clean, a file in many chunks arrives whole,
//! a clamd that is not running or answers nonsense is "unavailable", and a non-loopback host or
//! an unknown setting is refused before anything is sent.
#![allow(clippy::unwrap_used)]
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

const EICAR: &[u8] = b"X5O!P%@AP[4\\PZX54(P^)7CC)7}$EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$H+H*";

/// A stand-in clamd: answers each connection as the real one would, and counts the bytes of
/// each stream it received.
fn clamd(answer_nonsense: bool) -> (u16, std::sync::mpsc::Receiver<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            // The whole request is read before any answer, as clamd does: answering or closing
            // early makes some systems reset the connection instead.
            let mut command = Vec::new();
            let mut byte = [0];
            while stream.read_exact(&mut byte).is_ok() && byte[0] != 0 {
                command.push(byte[0]);
            }
            let reply: Vec<u8> = if command == b"zVERSION" {
                b"ClamAV 1.4.1/27500/Fri Nov 21 09:00:00 2026\0".to_vec()
            } else {
                let mut data = Vec::new();
                loop {
                    let mut length = [0; 4];
                    stream.read_exact(&mut length).unwrap();
                    let length = u32::from_be_bytes(length) as usize;
                    if length == 0 {
                        break;
                    }
                    let mut piece = vec![0; length];
                    stream.read_exact(&mut piece).unwrap();
                    data.extend(piece);
                }
                tx.send(data.len()).unwrap();
                if answer_nonsense {
                    b"stream: INSTREAM size limit exceeded. ERROR\0".to_vec()
                } else if data.windows(EICAR.len()).any(|w| w == EICAR) {
                    b"stream: Win.Test.EICAR_HDB-1 FOUND\0".to_vec()
                } else {
                    b"stream: OK\0".to_vec()
                }
            };
            let _ = stream.write_all(&reply);
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (port, rx)
}

fn scan(settings: &str, bytes: &[u8]) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_native-clamav-scan"));
    command.arg("--scan").env_clear();
    // As the sandbox does: Windows sockets do not start without SystemRoot.
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    let mut child = command
        .env("KYUBI_SCAN_SETTINGS", settings)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Refused settings are answered before the file is read: the pipe may already be closed.
    let _ = child.stdin.take().unwrap().write_all(bytes);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn the_test_file_is_flagged_and_an_ordinary_file_is_clean() {
    let (port, seen) = clamd(false);
    let settings = format!("clamd_port = \"{port}\"\nchunk_bytes = \"1024\"\n");
    let infected = [b"PK\x03\x04 a workbook ".as_slice(), EICAR].concat();
    let flagged = scan(&settings, &infected);
    assert_eq!(flagged["verdict"], "flagged");
    assert_eq!(flagged["found"], "Win.Test.EICAR_HDB-1");
    // Many chunks: the whole file reaches clamd.
    let big = vec![7_u8; 10_000];
    let clean = scan(&settings, &big);
    assert_eq!(clean["verdict"], "clean");
    assert!(clean["by"].as_str().unwrap().starts_with("ClamAV 1.4.1"));
    assert_eq!(
        seen.iter().take(2).collect::<Vec<_>>(),
        [infected.len(), 10_000]
    );
}

#[test]
fn a_clamd_that_is_down_or_answers_nonsense_is_unavailable() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let down = scan(
        &format!("clamd_port = \"{closed}\"\ntimeout_ms = \"500\"\n"),
        b"x",
    );
    assert_eq!(down["verdict"], "unavailable", "{down}");
    let (port, _) = clamd(true);
    let odd = scan(&format!("clamd_port = \"{port}\"\n"), b"x");
    assert_eq!(odd["verdict"], "unavailable", "{odd}");
    assert!(
        odd["reason"]
            .as_str()
            .unwrap()
            .contains("could not scan it"),
        "{odd}"
    );
}

#[test]
fn settings_are_checked_before_anything_is_sent() {
    for settings in [
        "clamd_host = \"192.0.2.1\"\n",
        "unknown = 1\n",
        "clamd_port = \"0\"\n",
        "not toml [",
    ] {
        let said = scan(settings, b"x");
        assert_eq!(said["verdict"], "unavailable", "{settings}: {said}");
    }
    native_clamav_scan::manifest("p".into(), "0".repeat(64), 1).unwrap();
}

#[test]
fn the_package_installs_as_a_scanner_through_the_package_loader() {
    let root = tempfile::tempdir().unwrap();
    let installed = kyubi_config::packages::qualification::install_native(
        root.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-clamav-scan")),
        native_clamav_scan::manifest,
    )
    .unwrap();
    let manifest = &installed.package.manifest;
    assert_eq!(
        manifest.resources,
        kyubi_adapter_contract::adapter::ResourceKind::Scan
    );
    assert!(manifest.capabilities.is_empty());
    kyubi_config::installed_sources::resolve_native(
        &installed.state,
        &manifest.id,
        &manifest.version,
        &installed.package.digest,
        kyubi_config::bootstrap_policy().unwrap().packages,
    )
    .unwrap();
}
