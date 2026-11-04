//! `selvedge run` against `opc-plc` in Docker (M4): run, stop with SIGTERM, read, verify, run again.
//!
//! The binary itself is started, so what is tested is the whole command: configuration, log folder,
//! sources, sealing, signal handling and the exit status. A second process follows the log while
//! `run` writes it. Needs Docker, see `support/opc_plc.rs` in the connector crate's tests.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SELVEDGE: &str = env!("CARGO_BIN_EXE_selvedge");

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// A `selvedge` process whose output is collected on threads.
struct Process {
    child: Child,
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
}

impl Process {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(SELVEDGE)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let collect = |mut pipe: Box<dyn std::io::Read + Send>| {
            let text = Arc::new(Mutex::new(String::new()));
            let into = text.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    into.lock()
                        .unwrap()
                        .push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
            });
            text
        };
        let stdout = collect(Box::new(child.stdout.take().unwrap()));
        let stderr = collect(Box::new(child.stderr.take().unwrap()));
        Self {
            child,
            stdout,
            stderr,
        }
    }

    fn stdout(&self) -> String {
        self.stdout.lock().unwrap().clone()
    }

    /// Sends SIGTERM and waits for the exit, returning the exit code.
    fn terminate(&mut self) -> Option<i32> {
        let killed = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        self.wait(Duration::from_secs(60))
    }

    fn wait(&mut self, limit: Duration) -> Option<i32> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                // Let the reader threads take the last bytes.
                std::thread::sleep(Duration::from_millis(100));
                return status.code();
            }
            assert!(
                Instant::now() < deadline,
                "selvedge did not exit within {limit:?}; stderr: {}",
                self.stderr.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Runs `selvedge args` to its end: exit code and standard output.
fn selvedge(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(SELVEDGE).args(args).output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// The lines of `read --json` output, as JSON.
fn json_lines(text: &str) -> Vec<serde_json::Value> {
    text.lines()
        .filter(|l| l.starts_with('{'))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn config(dir: &Path, addr: std::net::SocketAddr) -> std::path::PathBuf {
    let text = format!(
        r#"[edge]
id = "edge-run"
log_dir = "{log}"

[[opcua.device]]
id = "plc"
endpoint = "opc.tcp://{addr}"
security = {{ mode = "none", acknowledge_insecure = true }}
publishing_interval_ms = 250

[[opcua.device.channel]]
node = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp"
encoding = "u32be"

[[opcua.device.channel]]
node = "nsu=http://microsoft.com/Opc/OpcPlc/;s=RandomSignedInt32"
encoding = "i32be"
"#,
        log = dir.join("raw").display()
    );
    let path = dir.join("channels.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn run_seals_readings_stops_cleanly_and_a_restart_records_the_downtime() {
    let _limit = support::limit::time_limit();
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = config(dir.path(), plc.addr());
    let config = config.to_str().unwrap();

    // First run, with a second process following the log while it is written.
    let started_first = now_ms();
    let mut first = Process::start(&["run", "--config", config]);
    std::thread::sleep(Duration::from_secs(3));
    let mut follower = Process::start(&[
        "read", "--follow", "--json", "--last", "1", "--config", config,
    ]);
    std::thread::sleep(Duration::from_secs(7));
    let followed = json_lines(&follower.stdout());
    follower.child.kill().unwrap();
    let _ = follower.child.wait();
    // One record was there to start with; the rest arrived while following.
    assert!(
        followed.iter().filter(|l| l["kind"] == "reading").count() >= 5,
        "read --follow showed too few readings while run was writing: {}",
        follower.stdout()
    );

    assert_eq!(
        first.terminate(),
        Some(0),
        "stderr: {}",
        first.stderr.lock().unwrap()
    );
    let stopped_first = now_ms();
    let summary = first.stdout();
    assert!(summary.contains("Edge:     edge-run"), "{summary}");
    assert!(
        summary.contains("2 mapped") || summary.contains("0 mapped, 2 unmapped"),
        "{summary}"
    );
    assert!(summary.contains("Stopped:"), "{summary}");

    // The log has values, and a closing gap per channel from the stop.
    let (code, shown) = selvedge(&["read", "--last", "1000", "--json", "--config", config]);
    assert_eq!(code, Some(0));
    let records = json_lines(&shown);
    let readings = records.iter().filter(|l| l["kind"] == "reading").count();
    assert!(readings >= 10, "{readings} readings in {shown}");
    let closing: Vec<_> = records
        .iter()
        .filter(|l| l["kind"] == "gap" && l["cause"] == "downtime")
        .collect();
    assert_eq!(closing.len(), 2, "one closing gap per channel: {closing:?}");
    for gap in &closing {
        assert!(gap["time_ms"].as_i64().unwrap() <= stopped_first);
        assert!(gap["last_seen_ms"].as_i64().unwrap() >= started_first);
    }
    let (code, verified) = selvedge(&["verify", "--config", config]);
    assert_eq!(code, Some(0), "{verified}");
    assert!(verified.contains("Hash chain: OK"), "{verified}");

    // Second run: a Downtime gap per channel, from the end of the first run to the start of this.
    let restarted = now_ms();
    let mut second = Process::start(&["run", "--config", config]);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(
        second.terminate(),
        Some(0),
        "stderr: {}",
        second.stderr.lock().unwrap()
    );
    let summary = second.stdout();
    assert!(
        summary.contains("2 channels resume after a downtime gap"),
        "{summary}"
    );

    let (code, shown) = selvedge(&[
        "read", "--gaps", "--since", "1h", "--json", "--config", config,
    ]);
    assert_eq!(code, Some(0));
    let covering: Vec<_> = json_lines(&shown)
        .into_iter()
        .filter(|l| {
            l["cause"] == "downtime"
                && l["last_seen_ms"].as_i64().unwrap() <= stopped_first
                && l["time_ms"].as_i64().unwrap() >= restarted
        })
        .collect();
    assert_eq!(
        covering.len(),
        2,
        "a downtime gap per channel covering the stop: {shown}"
    );
    let (code, verified) = selvedge(&["verify", "--config", config]);
    assert_eq!(code, Some(0), "{verified}");
    assert!(verified.contains("Hash chain: OK"), "{verified}");
}
