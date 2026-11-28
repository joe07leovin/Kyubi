//! Normal service-probe CLI: no service manager or retained-status fallback.
#![allow(clippy::unwrap_used)]
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};

#[path = "support/runtime_probe.rs"]
mod fixture;

fn run(kind: &str, reply: &[u8]) -> std::process::Output {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = fixture::settings(directory.path(), address);
    // A readable old observation cannot grant success in place of a current reply.
    std::fs::write(
        directory.path().join("status.json"),
        br#"{"collector":"running","fresh":true}"#,
    )
    .unwrap();
    let expected = format!("\"{kind}\"\n");
    let reply = reply.to_vec();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut frame = String::new();
        BufReader::new(&stream).read_line(&mut frame).unwrap();
        assert_eq!(frame, expected);
        stream.write_all(&reply).unwrap();
    });
    let result = fixture::command(&path, kind)
        .current_dir(directory.path())
        .output()
        .unwrap();
    // If CLI parsing/configuration failed before connecting, release the fixture's
    // accept as well. Its expected-request assertion then reports the failure.
    drop(std::net::TcpStream::connect(address));
    server.join().unwrap();
    result
}
#[test]
fn cli_asks_each_current_question_and_refuses_stopped_stale_and_malformed_replies() {
    let running = b"{\"phase\":\"running\",\"progress_age_ms\":0,\"dependencies_ready\":true}\n";
    for kind in ["startup", "liveness", "readiness"] {
        assert!(run(kind, running).status.success());
        assert!(
            !run(
                kind,
                b"{\"phase\":\"stopped\",\"progress_age_ms\":0,\"dependencies_ready\":true}\n"
            )
            .status
            .success()
        );
        assert!(
            !run(
                kind,
                b"{\"phase\":\"running\",\"progress_age_ms\":60000,\"dependencies_ready\":true}\n"
            )
            .status
            .success()
        );
        assert!(!run(kind, b"not json\n").status.success());
    }
    let recovering =
        b"{\"phase\":\"starting\",\"progress_age_ms\":300000,\"dependencies_ready\":false}\n";
    assert!(!run("startup", recovering).status.success());
    assert!(run("liveness", recovering).status.success());
    assert!(!run("readiness", recovering).status.success());
    let blocked =
        b"{\"phase\":\"blocked\",\"progress_age_ms\":60000,\"dependencies_ready\":false}\n";
    assert!(run("startup", blocked).status.success());
    assert!(run("liveness", blocked).status.success());
    assert!(!run("readiness", blocked).status.success());
    assert!(!run("readiness", &vec![b'x'; 1025]).status.success());
    assert!(!run("readiness", b"").status.success());
}
