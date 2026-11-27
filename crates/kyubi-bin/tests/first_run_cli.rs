//! The first run end to end with the real program: `kyubi first-run start` opens the front door
//! for the wizard and prints a code; `kyubi run` with no source yet serves the wizard alone; the
//! wizard makes the admin, gives the recovery key once, finishes, and is gone.
// Test-only file: a failed fixture should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};

#[path = "support/runtime_probe.rs"]
mod runtime_probe;

fn kyubi() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
}

fn prepare_test_door(path: &Path) {
    let mut settings: toml::Value =
        toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    settings["bind"] = toml::Value::String("127.0.0.1:0".to_owned());
    // The CLI fixture runs an unoptimised password hash, which can exceed the shipped deadline.
    settings["limits"]["connection_timeout_ms"] = toml::Value::Integer(30_000);
    std::fs::write(path, toml::to_string(&settings).unwrap()).unwrap();
}

/// One HTTP/1.1 request, closed after the answer: (status, body).
fn http(address: &str, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Type: application/json\r\n{auth}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let status = answer[9..12].parse().unwrap();
    let body = answer
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    (status, body)
}

fn value(body: &str, key: &str) -> String {
    let start = body.find(&format!("\"{key}\":\"")).unwrap() + key.len() + 4;
    body[start..].split('"').next().unwrap().to_owned()
}

#[test]
fn the_first_run_from_the_installer_s_code_to_gone() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("kyubi.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
            dir.path().join("state")
        ),
    )
    .unwrap();
    let start = kyubi()
        .args(["--config"])
        .arg(&config)
        .args(["first-run", "start"])
        .output()
        .unwrap();
    assert!(
        start.status.success(),
        "{}",
        String::from_utf8_lossy(&start.stderr)
    );
    let out = String::from_utf8(start.stdout).unwrap();
    let code = out
        .lines()
        .find_map(|l| l.strip_prefix("One-time code: "))
        .unwrap()
        .to_owned();
    assert!(out.contains("http://127.0.0.1:9470/#/first-run"), "{out}");
    prepare_test_door(&dir.path().join("front-door.toml"));

    let probe_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let probes = runtime_probe::settings(dir.path(), probe_listener.local_addr().unwrap());
    drop(probe_listener);
    let mut run = kyubi()
        .args(["--config"])
        .arg(&config)
        .arg("run")
        .env("KYUBI_PROBE_SETTINGS", &probes)
        .env("KYUBI_PROBE_SETTINGS_BYTES", "8192")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(run.stdout.take().unwrap()).lines();
    let mut address = None;
    for line in lines.by_ref().take(10) {
        let line = line.unwrap();
        if let Some(rest) = line.strip_prefix("Web front door: http://") {
            address = Some(rest.trim_end_matches('/').to_owned());
            break;
        }
    }
    let address = address.expect("the run did not open the front door");
    let result = std::panic::catch_unwind(|| {
        // A live first-run control plane has no configured data source yet.
        for kind in ["startup", "liveness"] {
            let checked = runtime_probe::command(&probes, kind).output().unwrap();
            assert!(checked.status.success(), "{checked:?}");
        }
        assert!(
            !runtime_probe::command(&probes, "readiness")
                .output()
                .unwrap()
                .status
                .success()
        );
        assert_eq!(http(&address, "GET", "/v1/first-run", None, "").0, 200);
        let body =
            format!(r#"{{"code":"{code}","name":"Anna","password":"correct horse battery"}}"#);
        let (status, answer) = http(&address, "POST", "/v1/first-run/admin", None, &body);
        assert_eq!(status, 200, "{answer}");
        let token = value(&answer, "token");
        let (status, answer) = http(&address, "POST", "/v1/first-run/recovery", Some(&token), "");
        assert_eq!(status, 200, "{answer}");
        assert_eq!(value(&answer, "key").len(), 24);
        let (status, _) = http(
            &address,
            "POST",
            "/v1/first-run/finish",
            Some(&token),
            r#"{"stored":true}"#,
        );
        assert_eq!(status, 200);
        assert_eq!(http(&address, "GET", "/v1/first-run", None, "").0, 410);
        assert_eq!(
            http(&address, "POST", "/v1/first-run/admin", None, &body).0,
            410
        );
        // The state holds no code, password or key.
        let state = std::fs::read_to_string(dir.path().join("state/first-run.json")).unwrap();
        assert!(!state.contains(&code) && !state.contains("correct horse"));
    });
    run.kill().unwrap();
    run.wait().unwrap();
    result.unwrap();
    // Readable retained observations, whether stopped or an old running sample,
    // cannot replace a current process after it is killed.
    for phase in [
        kyubi_adapter_contract::operations::Phase::Stopped,
        kyubi_adapter_contract::operations::Phase::Running,
    ] {
        let snapshot = kyubi_adapter_contract::operations::Snapshot {
            storage: None,
            version: 1,
            instance: kyubi_core::SeqId::FIRST,
            at: kyubi_core::TimestampMs::new(0),
            phase,
            sealed_values: 0,
            sealed_payload_bytes: 0,
            sealed_gaps: 0,
            values_rate: None,
            payload_rate: None,
            append: None,
            worst_append: None,
            append_failures: 0,
            raw_head: None,
            sources: vec![],
            faces: vec![],
            decision: None,
        };
        std::fs::write(
            dir.path()
                .join("state")
                .join(kyubi_collector::operations::FILE),
            serde_json::to_vec(&kyubi_collector::operations::encode(&snapshot)).unwrap(),
        )
        .unwrap();
        let retained = kyubi()
            .arg("--config")
            .arg(&config)
            .args(["status", "--json"])
            .output()
            .unwrap();
        assert!(retained.status.success(), "{retained:?}");
        for kind in ["startup", "liveness", "readiness"] {
            assert!(
                !runtime_probe::command(&probes, kind)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
    }
    // Set-up is over: a new code is refused.
    let again = kyubi()
        .args(["--config"])
        .arg(&config)
        .args(["first-run", "start"])
        .output()
        .unwrap();
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("set-up is finished"));
}

#[test]
fn the_service_makes_the_code_itself_and_leaves_it_for_the_installer() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("kyubi.toml");
    std::fs::write(
        &config,
        format!(
            "[edge]\nid = \"box-b\"\nstate_dir = {:?}\n",
            dir.path().join("state")
        ),
    )
    .unwrap();
    // What the installers run: the front door settings only, no state and no code.
    let prepare = kyubi()
        .args(["--config"])
        .arg(&config)
        .args(["first-run", "prepare"])
        .output()
        .unwrap();
    assert!(prepare.status.success(), "{prepare:?}");
    assert!(!dir.path().join("state/first-run.json").exists());
    prepare_test_door(&dir.path().join("front-door.toml"));

    let mut run = kyubi()
        .args(["--config"])
        .arg(&config)
        .arg("run")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(run.stdout.take().unwrap()).lines();
    let address = lines
        .by_ref()
        .take(10)
        .find_map(|l| {
            l.unwrap()
                .strip_prefix("Web front door: http://")
                .map(|r| r.trim_end_matches('/').to_owned())
        })
        .expect("the run did not open the front door");
    let result = std::panic::catch_unwind(|| {
        // The service made the state and the code under its own account.
        let file = std::fs::read_to_string(dir.path().join("state/first-run-code.txt")).unwrap();
        assert!(file.contains("/#/first-run"), "{file}");
        let code = file
            .lines()
            .find_map(|l| l.strip_prefix("One-time code: "))
            .unwrap()
            .to_owned();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join("state/first-run-code.txt"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the code file is the owner's only");
        }
        let (status, body) = http(&address, "GET", "/v1/first-run", None, "");
        assert_eq!(status, 200, "{body}");
        assert!(body.contains(r#""step":"admin""#), "{body}");
        // `first-run start` prints the service's code; it makes no new one.
        let start = kyubi()
            .args(["--config"])
            .arg(&config)
            .args(["first-run", "start"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&start.stdout).contains(&code));
        // Typed without its dash.
        let body = format!(
            r#"{{"code":"{}","name":"Anna","password":"correct horse battery"}}"#,
            code.replace('-', "")
        );
        let (status, answer) = http(&address, "POST", "/v1/first-run/admin", None, &body);
        assert_eq!(status, 200, "{answer}");
    });
    run.kill().unwrap();
    run.wait().unwrap();
    result.unwrap();
}
