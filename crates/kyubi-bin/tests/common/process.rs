//! A `kyubi` process for the end-to-end backfill tests: started, its output collected on
//! threads, stopped with SIGTERM; and `kyubi read --gaps` read back.

use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KYUBI: &str = env!("CARGO_BIN_EXE_kyubi");

/// A `kyubi` process whose output is collected on threads.
pub struct Process {
    child: Child,
    /// Everything it wrote to stderr so far.
    pub stderr: Arc<Mutex<String>>,
}

impl Process {
    /// Starts `kyubi` with `args`, logging at info.
    pub fn start(args: &[&str]) -> Self {
        let mut child = Command::new(KYUBI)
            .args(args)
            .env("RUST_LOG", "kyubi=info,kyubi_connectors=info")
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
        let _ = collect(Box::new(child.stdout.take().unwrap()));
        let stderr = collect(Box::new(child.stderr.take().unwrap()));
        Self { child, stderr }
    }

    /// Sends SIGTERM and waits (at most 60 s) for the exit code.
    pub fn terminate(&mut self) -> Option<i32> {
        let killed = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                std::thread::sleep(Duration::from_millis(100));
                return status.code();
            }
            assert!(
                Instant::now() < deadline,
                "kyubi did not exit; stderr: {}",
                self.stderr.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// What it wrote to stderr so far.
    pub fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// Sends SIGTERM and returns the exit code and how long the exit took.
    /// Panics if it has not exited within `limit`.
    pub fn terminate_timed(&mut self, limit: Duration) -> (Option<i32>, Duration) {
        let (code, took, forced) = self.terminate_bounded(limit);
        assert!(
            !forced,
            "kyubi did not exit within {limit:?}; stderr: {}",
            self.stderr.lock().unwrap()
        );
        (code, took)
    }

    /// Stops within `limit`, killing an overdue child so callers can still
    /// evaluate all remaining checks. The last item says a kill was needed.
    pub fn terminate_bounded(&mut self, limit: Duration) -> (Option<i32>, Duration, bool) {
        let began = Instant::now();
        let signalled = Command::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status()
            .unwrap();
        if !signalled.success() {
            let status = self.child.wait().unwrap();
            return (status.code(), began.elapsed(), false);
        }
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                let took = began.elapsed();
                std::thread::sleep(Duration::from_millis(100));
                return (status.code(), took, false);
            }
            if began.elapsed() >= limit {
                let _ = self.child.kill();
                let status = self.child.wait().unwrap();
                return (status.code(), began.elapsed(), true);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

// Disposable test children must not survive a failed assertion.
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Runs `kyubi args` to the end; it must exit 0. Returns stdout.
pub fn kyubi(args: &[&str]) -> String {
    let output = Command::new(KYUBI).args(args).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "kyubi {args:?}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Whether `read --gaps` shows a recovery (any outcome) for every gap it lists, and at least one
/// gap.
pub fn all_recovered(shown: &str) -> bool {
    let mut gaps = Vec::new();
    let mut recovered = Vec::new();
    for line in shown.lines() {
        let id = line.split_whitespace().next().unwrap_or("");
        if line.contains("GAP:") {
            gaps.push(id.to_owned());
        } else if let Some(rest) = line
            .split("RECOVERED: gap record ")
            .nth(1)
            .or_else(|| line.split("NOT RECOVERABLE: gap record ").nth(1))
        {
            recovered.push(rest.split(':').next().unwrap_or("").to_owned());
        }
    }
    !gaps.is_empty() && gaps.iter().all(|g| recovered.contains(g))
}
