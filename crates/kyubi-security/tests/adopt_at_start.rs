//! The endpoint the service manager passes is taken at process start: a child the program starts
//! afterwards holds none of it. Each test runs this test binary as the "service" (passed the
//! endpoint as a service manager passes it), which starts a child of its own and reports whether
//! that child holds the endpoint. The control run skips the adoption, so the check can fail.
#![allow(unsafe_code, clippy::unwrap_used, clippy::expect_used)]
// The two checks below are for Linux and Windows; elsewhere the file has nothing to run.
#![cfg(any(target_os = "linux", windows))]

const MODE: &str = "KYUBI_ADOPT_TEST_MODE";
const HELD: i32 = 10;
const NOT_HELD: i32 = 20;
const LEFT_IN_ENV: i32 = 30;

#[cfg(target_os = "linux")]
#[test]
fn a_child_started_after_adoption_at_start_holds_no_socket() {
    const NAME: &str = "a_child_started_after_adoption_at_start_holds_no_socket";
    if let Ok(mode) = std::env::var(MODE) {
        // The "service": passed descriptor 3 and LISTEN_PID/LISTEN_FDS, as systemd does.
        if mode == "adopt" {
            let started = kyubi_security::local::adopt_at_start();
            started.hardened.expect("hardened");
            let taken = started.endpoint.take().expect("a socket");
            assert!(taken.is_some(), "the socket was not taken");
            // Held, as the service holds it, while the child starts.
            std::mem::forget(taken);
            if std::env::var_os("LISTEN_FDS").is_some() || std::env::var_os("LISTEN_PID").is_some()
            {
                std::process::exit(LEFT_IN_ENV);
            }
        }
        let held = std::process::Command::new("sh")
            .args(["-c", "test -S /dev/fd/3"])
            .status()
            .expect("child")
            .success();
        std::process::exit(if held { HELD } else { NOT_HELD });
    }
    let dir = tempfile::tempdir().expect("dir");
    let listener =
        std::os::unix::net::UnixListener::bind(dir.path().join("people.sock")).expect("bind");
    let run = |mode: &str| {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::process::CommandExt as _;
        let raw = listener.as_raw_fd();
        let mut command = std::process::Command::new("sh");
        command
            .args([
                "-c",
                r#"LISTEN_PID=$$ LISTEN_FDS=1 exec "$0" --exact "$1" --nocapture --test-threads=1"#,
            ])
            .arg(std::env::current_exe().expect("exe"))
            .arg(NAME)
            .env(MODE, mode);
        // SAFETY: dup2 and fcntl are async-signal-safe. Descriptor 3 ends with close-on-exec
        // clear, as a descriptor systemd passes does (dup2 onto itself would leave it set).
        unsafe {
            command.pre_exec(move || {
                if raw != 3 && libc::dup2(raw, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::fcntl(3, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command.status().expect("service").code()
    };
    assert_eq!(
        run("keep"),
        Some(HELD),
        "the control: a passed socket that is not taken reaches the child"
    );
    assert_eq!(
        run("adopt"),
        Some(NOT_HELD),
        "a child holds the socket taken at start"
    );
}

#[cfg(windows)]
#[test]
fn a_child_started_after_adoption_at_start_holds_no_pipe() {
    use kyubi_security::local::windows::{HANDLE_ENV, Pipe, own_process, pipe_name};
    const NAME: &str = "a_child_started_after_adoption_at_start_holds_no_pipe";
    const VALUE: &str = "KYUBI_ADOPT_TEST_HANDLE";
    const SERVER: &str = "KYUBI_ADOPT_TEST_SERVER";
    let probe = |mode: &str| {
        std::process::Command::new(std::env::current_exe().expect("exe"))
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(MODE, mode)
            .status()
            .expect("child")
            .code()
    };
    if let Ok(mode) = std::env::var(MODE) {
        if mode == "probe" {
            // The child: is the handle value a pipe that the test's first process made?
            let value: usize = std::env::var(VALUE)
                .expect("value")
                .parse()
                .expect("number");
            let server: u32 = std::env::var(SERVER).expect("pid").parse().expect("number");
            let held = Pipe::adopt(value)
                .ok()
                .and_then(|pipe| pipe.server_process().ok())
                == Some(server);
            std::process::exit(if held { HELD } else { NOT_HELD });
        }
        // The "service": passed the pipe as the service host passes it.
        if mode == "adopt" {
            let started = kyubi_security::local::adopt_at_start();
            started.hardened.expect("hardened");
            let taken = started.endpoint.take().expect("a pipe");
            assert!(taken.is_some(), "the pipe was not taken");
            // Held, as the service holds it, while the child starts.
            std::mem::forget(taken);
            if std::env::var_os(HANDLE_ENV).is_some() {
                std::process::exit(LEFT_IN_ENV);
            }
        }
        std::process::exit(probe("probe").unwrap_or(-1));
    }
    let name = pipe_name(&format!("adopt-test-{}", own_process()));
    let pipe = Pipe::create_with(&name, "D:P(A;;GA;;;OW)(A;;GA;;;SY)", true).expect("pipe");
    let run = |mode: &str| {
        std::process::Command::new(std::env::current_exe().expect("exe"))
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(MODE, mode)
            .env(HANDLE_ENV, pipe.handle_text())
            .env(VALUE, pipe.handle_text())
            .env(SERVER, own_process().to_string())
            .status()
            .expect("service")
            .code()
    };
    assert_eq!(
        run("keep"),
        Some(HELD),
        "the control: a passed pipe that is not taken reaches the child"
    );
    assert_eq!(
        run("adopt"),
        Some(NOT_HELD),
        "a child holds the pipe taken at start"
    );
}
