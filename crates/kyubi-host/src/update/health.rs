//! The new version's own probe: its `status --json` against the running configuration. Healthy
//! when the run reports `running`, sampled after the switch, by an instance that is not the one
//! that ran before, with no role stopped.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
}

impl StatusProbe {
    fn answer(&self) -> Result<Value, String> {
        let mut child = Command::new(&self.program)
            .args(&self.args)
            .arg("--config")
            .arg(&self.config)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the probe did not start: {e}"))?;
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if started.elapsed() < self.timeout => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the probe did not answer in time".into());
                }
                Err(e) => return Err(format!("the probe: {e}")),
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("the probe: {e}"))?;
        if !output.status.success() {
            return Err(format!("the probe ended with {}", output.status));
        }
        serde_json::from_slice(&output.stdout)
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
