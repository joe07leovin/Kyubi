//! The new version's own probe: its `status --json` against the running configuration. Healthy
//! when the run reports `running`, sampled after the switch, by an instance that is not the one
//! that ran before, with no role stopped.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use kyubi_process::{Admission, ManagedChild, ProcessSpec};

use serde_json::Value;

/// Asks whether the running Kyubi is healthy.
pub trait Probe {
    /// The instance running now, if one answers: taken before the switch, so a new one is told apart.
    fn instance(&self) -> Option<u64>;
    /// Healthy since `since_ms`, by an instance other than `before`; otherwise why not.
    fn healthy(&self, since_ms: i64, before: Option<u64>) -> Result<(), String>;
}

/// The probe as a program run: the active program with the probe arguments and the configuration.
pub struct StatusProbe {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub config: PathBuf,
    pub timeout: Duration,
    /// Largest captured stdout answer, in bytes, supplied by the update settings.
    pub output_bytes: NonZeroUsize,
}

impl StatusProbe {
    fn answer(&self) -> Result<Value, String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("the probe runtime: {e}"))?
            .block_on(self.answer_async())
    }

    async fn answer_async(&self) -> Result<Value, String> {
        use tokio::io::AsyncReadExt as _;
        let until = tokio::time::Instant::now()
            .checked_add(self.timeout)
            .ok_or("the probe deadline cannot be represented")?;
        let read_limit = self
            .output_bytes
            .checked_add(1)
            .and_then(|limit| u64::try_from(limit.get()).ok())
            .ok_or("the probe byte budget cannot be represented")?;
        let executable =
            std::path::absolute(&self.program).map_err(|e| format!("the probe program: {e}"))?;
        let mut arguments: Vec<std::ffi::OsString> =
            self.args.iter().map(|arg| arg.as_str().into()).collect();
        arguments.extend(["--config".into(), self.config.clone().into_os_string()]);
        let spec = ProcessSpec {
            executable,
            arguments,
            // The signed program has the same configured environment as its updater,
            // matching the preceding Command launch. No environment value is logged.
            environment: std::env::vars_os().collect(),
            // Not a package: Kyubi's own program, just installed by the updater after its
            // signature was checked; package pins do not apply to it.
            checked: Vec::new(),
        };
        // One owned child is intrinsic to one synchronous probe invocation, not a scheduler.
        let admission = Admission::new(NonZeroUsize::MIN).map_err(|e| e.to_string())?;
        let mut owned = ManagedChild::spawn(&spec, admission.acquire().map_err(|e| e.to_string())?)
            .map_err(|e| format!("the probe did not start: {e}"))?;
        drop(owned.get().map_err(|e| e.to_string())?.stdin.take());
        let stdout = owned
            .get()
            .map_err(|e| e.to_string())?
            .stdout
            .take()
            .ok_or("the probe has no output pipe")?;
        let child = owned.get().map_err(|e| e.to_string())?;
        let result = tokio::time::timeout_at(until, async {
            let read = async {
                let mut bytes = Vec::new();
                stdout.take(read_limit).read_to_end(&mut bytes).await?;
                if bytes.len() > self.output_bytes.get() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "probe output exceeds its configured byte budget",
                    ));
                }
                Ok::<_, std::io::Error>(bytes)
            };
            let (bytes, status) = tokio::try_join!(read, child.wait())?;
            if !status.success() {
                return Err(std::io::Error::other(format!(
                    "the probe ended with {status}"
                )));
            }
            Ok(bytes)
        })
        .await;
        let result = match result {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(_) => Err("the probe did not answer in time".into()),
        };
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(failure) => {
                // Stop and reap before returning or destroying the one-thread runtime.
                // ManagedChild remains the cancellation fallback and holds its permit.
                let child = owned.get().map_err(|e| e.to_string())?;
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    let _ = child.start_kill();
                }
                child
                    .wait()
                    .await
                    .map_err(|e| format!("the probe could not be reaped: {e}"))?;
                return Err(failure);
            }
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("the probe's answer is not readable: {e}"))
    }
}

impl Probe for StatusProbe {
    fn instance(&self) -> Option<u64> {
        self.answer().ok().and_then(|v| v["instance"].as_u64())
    }
    fn healthy(&self, since_ms: i64, before: Option<u64>) -> Result<(), String> {
        judge(&self.answer()?, since_ms, before)
    }
}

/// Whether a status answer shows a healthy new run.
pub fn judge(status: &Value, since_ms: i64, before: Option<u64>) -> Result<(), String> {
    let phase = status["phase"].as_str().unwrap_or("unknown");
    if phase != "running" {
        return Err(format!("the run is {phase}"));
    }
    let at = status["at_ms"].as_i64().ok_or("the status has no time")?;
    if at < since_ms {
        return Err("the status was written before the switch".into());
    }
    let instance = status["instance"]
        .as_u64()
        .ok_or("the status has no instance")?;
    if before == Some(instance) {
        return Err("the run before the switch is still the one answering".into());
    }
    if let Some(stopped) = status["stoppedRoles"].as_array().filter(|r| !r.is_empty()) {
        return Err(format!("{} role(s) stopped", stopped.len()));
    }
    Ok(())
}

/// Ask until healthy or the deadline passes; the last reason is said when it never is.
pub fn wait_healthy(
    probe: &dyn Probe,
    since_ms: i64,
    before: Option<u64>,
    deadline_ms: i64,
    every: Duration,
    now: &dyn Fn() -> i64,
    sleep: &dyn Fn(Duration),
) -> Result<(), String> {
    loop {
        let last = match probe.healthy(since_ms, before) {
            Ok(()) => return Ok(()),
            Err(reason) => reason,
        };
        if now() + i64::try_from(every.as_millis()).unwrap_or(i64::MAX) > deadline_ms {
            return Err(last);
        }
        sleep(every);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(mode: &str) -> (tempfile::TempDir, StatusProbe, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let settings =
            crate::update::settings::Settings::parse(include_str!("../../update.toml")).unwrap();
        let pid = dir.path().join("child.pid");
        let config = dir.path().join("probe.json");
        // Fixture policy, independent of a site's chosen default; several native pipe
        // capacities of valid JSON must be allowed so waiting-before-draining fails.
        let output_bytes = NonZeroUsize::new(4 * 1024 * 1024).unwrap();
        std::fs::write(
            &config,
            serde_json::to_vec(&json!({
                "pid_file": &pid,
                "output_bytes": output_bytes.get(),
                "padding_bytes": output_bytes.get() * 3 / 4,
                "linger_seconds": settings.health_seconds,
            }))
            .unwrap(),
        )
        .unwrap();
        let script =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe_fixture.py");
        let probe = StatusProbe {
            program: std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON")
                .expect("set KYUBI_TEST_PLUGIN_PYTHON to the configured Python fixture runtime")
                .into(),
            args: vec![script.to_string_lossy().into_owned(), mode.into()],
            config,
            timeout: Duration::from_secs(settings.probe_every_seconds),
            output_bytes,
        };
        (dir, probe, pid)
    }

    fn child_is_absent(pid: &std::path::Path) -> bool {
        let pid: u32 = std::fs::read_to_string(pid).unwrap().parse().unwrap();
        let mut command = if cfg!(windows) {
            let mut command = std::process::Command::new("powershell.exe");
            command.args(["-NoProfile", "-NonInteractive", "-Command",
                "if (Get-Process -Id ([uint32]$env:KYUBI_PROBE_FIXTURE_PID) -ErrorAction SilentlyContinue) { exit 1 }; exit 0"])
                .env("KYUBI_PROBE_FIXTURE_PID", pid.to_string());
            command
        } else {
            let mut command = std::process::Command::new("ps");
            command.args(["-p", &pid.to_string(), "-o", "pid="]);
            command
        };
        let status = command
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        if cfg!(windows) {
            status.success()
        } else {
            status.code() == Some(1)
        }
    }

    #[test]
    fn a_valid_answer_larger_than_the_pipe_is_drained_before_the_child_exits() {
        let (_dir, probe, pid) = fixture("large");
        let answer = probe.answer().unwrap();
        assert!(answer["padding"].as_str().unwrap().len() > 1024 * 1024);
        judge(&answer, 1000, Some(8)).unwrap();
        assert!(child_is_absent(&pid));
    }

    #[test]
    fn excess_stdout_is_refused_by_its_captured_budget_and_the_child_is_reaped() {
        let (_dir, mut probe, pid) = fixture("oversize");
        for bytes in [4096, 32768] {
            probe.output_bytes = NonZeroUsize::new(bytes).unwrap();
            let error = probe.answer().unwrap_err();
            assert!(error.contains("configured byte budget"), "{error}");
            assert!(child_is_absent(&pid));
        }
    }

    #[test]
    fn a_silent_child_times_out_and_is_reaped_before_returning() {
        let (_dir, probe, pid) = fixture("hang");
        assert!(
            probe
                .answer()
                .unwrap_err()
                .contains("did not answer in time")
        );
        assert!(child_is_absent(&pid));
    }

    #[test]
    fn bad_json_and_a_failed_exit_are_refused_without_echoing_stdout() {
        for mode in ["bad", "exit"] {
            let (_dir, probe, pid) = fixture(mode);
            let error = probe.answer().unwrap_err();
            assert!(!error.contains("PROBE-FIXTURE-SECRET"));
            if mode == "exit" {
                assert!(error.contains("ended with"), "{error}");
            } else {
                assert!(error.contains("not readable"), "{error}");
            }
            assert!(child_is_absent(&pid));
        }
    }

    #[tokio::test]
    async fn cancellation_uses_the_existing_child_owner_to_kill_and_reap() {
        let (_dir, probe, pid) = fixture("hang");
        let deadline = tokio::time::Instant::now() + probe.timeout;
        let running = tokio::spawn(async move { probe.answer_async().await });
        while !pid.is_file() {
            assert!(
                !running.is_finished(),
                "fixture ended before publishing its PID"
            );
            assert!(
                tokio::time::Instant::now() < deadline,
                "fixture did not start"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        loop {
            tokio::task::yield_now().await;
            if child_is_absent(&pid) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "cancelled child was left running"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[test]
    fn existing_update_settings_inherit_only_the_new_shipped_probe_cap() {
        let text = include_str!("../../update.toml");
        let mut older: toml::Table = toml::from_str(text).unwrap();
        let value = older.remove("probe_output_bytes").unwrap();
        let read =
            crate::update::settings::Settings::parse(&toml::to_string(&older).unwrap()).unwrap();
        assert_eq!(
            read.probe_output_bytes.get() as i64,
            value.as_integer().unwrap()
        );
        older.insert("probe_output_bytes".into(), toml::Value::Integer(0));
        assert!(
            crate::update::settings::Settings::parse(&toml::to_string(&older).unwrap()).is_err()
        );
    }

    #[test]
    fn only_a_new_running_instance_after_the_switch_is_healthy() {
        let ok = json!({"phase": "running", "at_ms": 2000, "instance": 9});
        assert!(judge(&ok, 1000, Some(8)).is_ok());
        assert!(
            judge(
                &json!({"phase": "failed", "at_ms": 2000, "instance": 9}),
                1000,
                Some(8)
            )
            .is_err()
        );
        assert!(
            judge(
                &json!({"phase": "running", "at_ms": 500, "instance": 9}),
                1000,
                Some(8)
            )
            .is_err()
        );
        assert!(
            judge(
                &json!({"phase": "running", "at_ms": 2000, "instance": 8}),
                1000,
                Some(8)
            )
            .is_err()
        );
        assert!(judge(&json!({"phase": "running", "at_ms": 2000, "instance": 9, "stoppedRoles": [{"name": "the screen role"}]}), 1000, Some(8)).is_err());
        assert!(judge(&json!({"garbage": true}), 1000, None).is_err());
    }
}
