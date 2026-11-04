//! Microsoft's `opc-plc` in Docker (ADR 0008, "Testing"): one container
//! shared by every test binary of a `cargo test` run, and private ones for
//! tests that restart or pause the server.
//!
//! No Docker is a failure, not a silent skip: without it [`shared`] panics
//! and says why. `SELVEDGE_SKIP_DOCKER_TESTS=1` skips explicitly, with a
//! warning; CI refuses to run with it set.
//!
//! The shared container belongs to the test binary's parent process
//! (`cargo test`, or the shell when a binary is run directly). The first
//! binary that needs it creates it under a name derived from that process
//! id, and the others find it by that name. A watcher shell, started before
//! the container and detached from the test process, removes it once the
//! parent is gone.
//!
//! A private container is removed when its test process ends, however it
//! ends (passed, panicked, killed, Ctrl-C): a reaper shell started before
//! the container waits for the end of its stdin, which this process holds
//! open, and then removes every container labelled with this run's id.
//!
//! Killing the whole process tree at once (as an interrupted tool or CI
//! step can) kills the watcher and the reaper too. So each start also
//! removes orphans: `opc-plc` test containers whose owning process no
//! longer exists. Such a leftover keeps simulating and slows every later
//! test run.

use std::io::Write as _;
use std::net::SocketAddr;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The image, pinned by digest (multi-arch: amd64, arm64, arm/v7).
/// `opc-plc` v2.12.48, built 2025-11-20.
pub const IMAGE: &str = "mcr.microsoft.com/iotedge/opc-plc@sha256:fa926a6fc4a58d77abe034c8483d91e91aa768c5a50ea3f5d86e45b66d955486";

/// The port `opc-plc` listens on inside the container.
const CONTAINER_PORT: u16 = 50000;

/// Printed by `opc-plc` once the server accepts sessions.
const READY_LINE: &str = "PLC simulation started";

const READY_TIMEOUT: Duration = Duration::from_secs(120);

/// Only the nodes the tests use. `Telemetry/Basic` (StepUp,
/// AlternatingBoolean, RandomSignedInt32, RandomUnsignedInt32) and the
/// reference nodes (`ReferenceTest`) are always there; one fast node
/// (FastUInt1, the default) is kept for the slow-consumer test. The other
/// optional groups are switched off: slow, GUID and ByteString nodes, and
/// the dip, spike and trend anomalies.
const ONLY_NEEDED_NODES: &[&str] = &[
    "--slownodes=0",
    "--fastnodes=1",
    "--guidnodes=0",
    "--veryfastbsnodes=0",
    "--nodips",
    "--nospikes",
    "--nonegtrend",
    "--nopostrend",
];

/// The variable that skips the Docker tests on a developer machine.
pub const SKIP_VARIABLE: &str = "SELVEDGE_SKIP_DOCKER_TESTS";

/// A running `opc-plc` container.
pub struct OpcPlc {
    id: String,
    addr: SocketAddr,
    /// A private container's reaper, held open until the process ends; it
    /// then removes the container. `None` for the shared one, which its
    /// watcher removes.
    _reaper: Option<Mutex<(Child, ChildStdin)>>,
}

impl OpcPlc {
    /// Where the server is reachable from the host.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The container id, for `docker restart` and the like.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The container's log so far, for failure messages.
    pub fn logs(&self) -> String {
        container_logs(&self.id)
    }

    /// Restarts the server (`docker restart`) and waits until it accepts
    /// sessions again. Its sessions and subscriptions are gone; its port
    /// stays (private containers only: [`private`] publishes a fixed one).
    pub fn restart(&self) {
        let started = container_logs(&self.id).matches(READY_LINE).count();
        docker(&["restart", "--time", "1", &self.id]);
        wait_until_ready(&self.id, started + 1);
    }

    /// Stops the server (`docker stop`): its connections close and its
    /// port refuses until [`start`](Self::start) (private containers only).
    pub fn stop(&self) {
        docker(&["stop", "--time", "1", &self.id]);
    }

    /// Starts a stopped server again and waits until it accepts sessions.
    /// Its sessions, subscriptions and values start afresh.
    pub fn start(&self) {
        let started = container_logs(&self.id).matches(READY_LINE).count();
        docker(&["start", &self.id]);
        wait_until_ready(&self.id, started + 1);
    }

    /// Freezes the server (`docker pause`): connections stay open, nothing
    /// is answered.
    pub fn pause(&self) {
        docker(&["pause", &self.id]);
    }

    /// Lets a paused server go on.
    pub fn unpause(&self) {
        docker(&["unpause", &self.id]);
    }
}

/// Whether the Docker tests are skipped explicitly; warns if so.
fn skipped() -> bool {
    let skip = std::env::var_os(SKIP_VARIABLE).is_some_and(|v| !v.is_empty());
    if skip {
        eprintln!(
            "WARNING: {SKIP_VARIABLE} is set: skipping a test that needs opc-plc in Docker. \
             CI never skips it."
        );
    }
    skip
}

/// The `opc-plc` shared by every test binary of this `cargo test` run,
/// started by the first that needs it. `None` when the Docker tests are
/// skipped explicitly; the test then returns early. Never restart or pause
/// it: other tests and binaries use it.
///
/// Panics when Docker is not available or the server does not start.
pub fn shared() -> Option<&'static OpcPlc> {
    assert!(
        cfg!(unix) || std::env::var_os(SKIP_VARIABLE).is_some(),
        "Windows Docker fixtures require SELVEDGE_SKIP_DOCKER_TESTS=1; Linux CI covers Docker"
    );
    if skipped() {
        return None;
    }
    static PLC: OnceLock<OpcPlc> = OnceLock::new();
    Some(PLC.get_or_init(start_shared))
}

/// A container for one test alone, for tests that restart or pause the
/// server. It publishes a fixed port, so a restart keeps it. Removed with
/// the others when the process ends.
pub fn private() -> Option<OpcPlc> {
    private_with(&[], &[])
}

/// Like [`private`], with extra `docker run` options (before the image)
/// and extra `opc-plc` arguments (after it). Its certificate names only
/// the container's host name, unless `plc_args` adds names.
pub fn private_with(docker_options: &[&str], plc_args: &[&str]) -> Option<OpcPlc> {
    private_image(IMAGE, docker_options, plc_args)
}

/// Like [`private_with`], from `image` (one built on [`IMAGE`], such as
/// [`faketime_image`]).
pub fn private_image(image: &str, docker_options: &[&str], plc_args: &[&str]) -> Option<OpcPlc> {
    assert!(
        cfg!(unix) || std::env::var_os(SKIP_VARIABLE).is_some(),
        "Windows Docker fixtures require SELVEDGE_SKIP_DOCKER_TESTS=1; Linux CI covers Docker"
    );
    if skipped() {
        return None;
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or_else(|e| panic!("cannot find a free port: {e}"));
    require_docker();
    remove_orphans();
    static STARTED: AtomicU64 = AtomicU64::new(0);
    let run = format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
        STARTED.fetch_add(1, Ordering::Relaxed)
    );
    let reaper = start_reaper(&run_label(&run));
    // A private container is restarted; with `--rm`, Docker sometimes
    // removes it during `docker restart`. The reaper removes it either way.
    let mut options = vec!["--rm=false"];
    options.extend_from_slice(docker_options);
    let created = run_container(image, &run, &options, &port.to_string(), plc_args)
        .unwrap_or_else(|e| panic!("`docker run` failed: {e}"));
    Some(ready(created, Some(Mutex::new(reaper))))
}

/// Starts the shared container, or finds the one another test binary of
/// this run started.
fn start_shared() -> OpcPlc {
    require_docker();
    remove_orphans();
    #[cfg(unix)]
    let owner = std::os::unix::process::parent_id();
    #[cfg(not(unix))]
    let owner = std::process::id();
    let name = format!("selvedge-opc-plc-{owner}");
    // The run label starts with the owner's process id, so that a container
    // whose owner is gone counts as an orphan.
    let run = format!("{owner}-shared");
    let mut watcher = start_watcher(owner, &name);
    // Its certificate names the addresses tests connect to, so a secured
    // test passes the host name check once it trusts the certificate.
    let names = ["--certdnsnames=localhost,127.0.0.1"];
    match run_container(IMAGE, &run, &["--rm", "--name", &name], "", &names) {
        Ok(id) => ready(id, None),
        // Another binary created it first (Docker refuses a second container
        // with the same name); that binary's watcher removes it.
        Err(e) if e.contains("is already in use") => {
            let _ = watcher.kill();
            let _ = watcher.wait();
            ready(name, None)
        }
        Err(e) => panic!("`docker run` failed: {e}"),
    }
}

/// The label that marks one run's containers.
fn run_label(run: &str) -> String {
    format!("selvedge-test-run={run}")
}

/// Runs a container with only the nodes the tests need, labelled with
/// `run`, its port published on `host_port` of 127.0.0.1 (Docker picks
/// one if empty), with `docker run` `options` and extra `plc_args`.
/// Returns its id, or Docker's error output.
fn run_container(
    image: &str,
    run: &str,
    options: &[&str],
    host_port: &str,
    plc_args: &[&str],
) -> Result<String, String> {
    let label = run_label(run);
    let publish = format!("127.0.0.1:{host_port}:{CONTAINER_PORT}");
    let portnum = format!("--portnum={CONTAINER_PORT}");
    let mut args = vec!["run", "--detach"];
    args.extend_from_slice(options);
    args.extend_from_slice(&[
        "--label",
        "selvedge-test=opc-plc",
        "--label",
        &label,
        "--publish",
        &publish,
        image,
        &portnum,
        // Offer the security mode None endpoint: most tests use it, and
        // the read-only proof runs with it as well as with SignAndEncrypt.
        "--unsecuretransport",
        // Accept any client certificate, for the secured tests.
        "--autoaccept",
    ]);
    args.extend_from_slice(ONLY_NEEDED_NODES);
    args.extend_from_slice(plc_args);
    let out = Command::new("docker")
        .args(&args)
        .output()
        .map_err(|e| format!("cannot run docker: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Waits until the container (by id or name) accepts sessions.
fn ready(container: String, reaper: Option<Mutex<(Child, ChildStdin)>>) -> OpcPlc {
    let addr = published_addr(&container);
    wait_until_ready(&container, 1);
    OpcPlc {
        id: container,
        addr,
        _reaper: reaper,
    }
}

fn require_docker() {
    let ok = Command::new("docker")
        .args(["version", "--format", "{{.Server.Version}}"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    assert!(
        ok,
        "the OPC UA tests need Docker (ADR 0008), and `docker version` failed. \
         Start Docker, or set {SKIP_VARIABLE}=1 to skip these tests on this machine."
    );
}

/// Removes `opc-plc` test containers whose run's process is gone. The run
/// label starts with the process id (`<pid>-<nanos>`).
fn remove_orphans() {
    let listed = docker(&[
        "ps",
        "--all",
        "--filter",
        "label=selvedge-test=opc-plc",
        "--format",
        "{{.ID}} {{.Label \"selvedge-test-run\"}}",
    ]);
    for line in listed.lines() {
        let Some((id, run)) = line.split_once(' ') else {
            continue;
        };
        let Some(pid) = run.split('-').next().filter(|p| !p.is_empty()) else {
            continue;
        };
        // `ps -p` finds the process whoever owns it (`kill -0` would fail
        // for another user's live process).
        let alive = Command::new("ps")
            .args(["-p", pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            eprintln!("removing orphaned opc-plc container {id} (process {pid} is gone)");
            let _ = Command::new("docker")
                .args(["rm", "--force", id])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

/// A shell that ignores Ctrl-C and hang-ups, waits for its stdin to close,
/// then removes this run's containers.
fn start_reaper(label: &str) -> (Child, ChildStdin) {
    let mut child = Command::new("sh")
        .args([
            "-c",
            r#"trap '' INT TERM HUP
cat >/dev/null
docker ps --all --quiet --filter "label=$1" | xargs docker rm --force >/dev/null 2>&1"#,
            "selvedge-opc-plc-reaper",
            label,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the container reaper");
    let mut stdin = child.stdin.take().expect("the reaper's stdin");
    // Fails early if the reaper is already gone.
    stdin.write_all(b"\n").expect("reach the container reaper");
    (child, stdin)
}

/// A shell that ignores Ctrl-C and hang-ups, waits until process `owner`
/// is gone, then removes container `name`. It outlives this test process:
/// its output goes nowhere, so `cargo test` does not wait for it.
fn start_watcher(owner: u32, name: &str) -> Child {
    Command::new("sh")
        .args([
            "-c",
            r#"trap '' INT TERM HUP
while ps -p "$1" >/dev/null 2>&1; do sleep 1; done
docker rm --force "$2" >/dev/null 2>&1"#,
            "selvedge-opc-plc-watcher",
            &owner.to_string(),
            name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the container watcher")
}

fn published_addr(id: &str) -> SocketAddr {
    let output = docker(&["port", id, &format!("{CONTAINER_PORT}/tcp")]);
    let first = output.lines().next().unwrap_or_default();
    first
        .parse()
        .unwrap_or_else(|e| panic!("`docker port` printed {output:?}: {e}"))
}

/// Waits until the log shows the ready line `times` times: once after a
/// start, once more after each restart (the log keeps earlier runs).
fn wait_until_ready(id: &str, times: usize) {
    let started = Instant::now();
    loop {
        let logs = container_logs(id);
        if logs.matches(READY_LINE).count() >= times {
            return;
        }
        assert!(
            started.elapsed() < READY_TIMEOUT,
            "opc-plc did not print {READY_LINE:?} within {READY_TIMEOUT:?}. Its log:\n{logs}"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn container_logs(id: &str) -> String {
    match Command::new("docker").args(["logs", id]).output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            text
        }
        Err(e) => format!("(`docker logs` failed: {e})"),
    }
}

/// Runs `docker` and returns its standard output; panics with its error
/// output on failure.
/// The local image of [`IMAGE`] with libfaketime, built once per run (Docker
/// caches the layers). Run it with [`faketime_options`] to give the server a
/// wall clock of its own, moved by writing to a file; its monotonic clock is
/// left alone.
pub fn faketime_image() -> &'static str {
    const TAG: &str = "selvedge-test/opc-plc-faketime:1";
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        require_docker();
        let dockerfile = format!(
            "FROM {IMAGE}\n\
             USER root\n\
             RUN apt-get update && apt-get install -y --no-install-recommends libfaketime \
                 && rm -rf /var/lib/apt/lists/* \
                 && ln -s /usr/lib/$(uname -m)-linux-gnu/faketime/libfaketime.so.1 /usr/local/lib/libfaketime.so.1\n\
             USER 1654\n"
        );
        let mut build = Command::new("docker")
            .args(["build", "--quiet", "-t", TAG, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("cannot run `docker build`: {e}"));
        build
            .stdin
            .take()
            .map(|mut s| s.write_all(dockerfile.as_bytes()))
            .transpose()
            .unwrap_or_else(|e| panic!("cannot write the Dockerfile: {e}"));
        let out = build
            .wait_with_output()
            .unwrap_or_else(|e| panic!("`docker build` failed: {e}"));
        assert!(
            out.status.success(),
            "`docker build` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    });
    TAG
}

/// `docker run` options for [`faketime_image`]: the server's wall clock is
/// offset by what `dir/faketime` holds (libfaketime syntax, such as `+0`,
/// `+3600`, `-3600`), read again at every call.
pub fn faketime_options(dir: &std::path::Path) -> Vec<String> {
    vec![
        "-e".into(),
        "LD_PRELOAD=/usr/local/lib/libfaketime.so.1".into(),
        "-e".into(),
        "FAKETIME_TIMESTAMP_FILE=/faketime/faketime".into(),
        "-e".into(),
        "FAKETIME_NO_CACHE=1".into(),
        "-e".into(),
        "FAKETIME_DONT_FAKE_MONOTONIC=1".into(),
        "-v".into(),
        format!("{}:/faketime:ro", dir.display()),
    ]
}

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker")
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run `docker {}`: {e}", args.join(" ")));
    assert!(
        out.status.success(),
        "`docker {}` failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}
