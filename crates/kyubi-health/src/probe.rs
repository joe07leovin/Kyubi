//! What the guard measures, behind one port: the program's resident memory, its CPU time and
//! the free bytes of the log's volume. A system this build cannot measure says so (never zero).
use std::path::Path;

/// Measures the box.
pub trait Probe: Send {
    /// Resident memory of this program, bytes.
    ///
    /// # Errors
    /// Not measurable here, with why.
    fn memory_bytes(&self) -> Result<u64, String>;
    /// CPU time this program has used, milliseconds (user and system).
    ///
    /// # Errors
    /// Not measurable here, with why.
    fn cpu_ms(&self) -> Result<u64, String>;
    /// Bytes available on the volume holding `directory`.
    ///
    /// # Errors
    /// Not measurable, with why.
    fn free_bytes(&self, directory: &Path) -> Result<u64, String> {
        kyubi_fs::volume_bytes(directory)
            .map(|v| v.available)
            .map_err(|e| e.to_string())
    }
}

/// This box's probe.
#[derive(Debug, Default, Clone, Copy)]
pub struct System;

#[cfg(target_os = "linux")]
impl Probe for System {
    fn memory_bytes(&self) -> Result<u64, String> {
        let status = std::fs::read_to_string("/proc/self/status").map_err(|e| e.to_string())?;
        status
            .lines()
            .find_map(|l| l.strip_prefix("VmRSS:"))
            .and_then(|v| v.trim().strip_suffix("kB"))
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|kb| kb.saturating_mul(1024))
            .ok_or_else(|| "/proc/self/status has no VmRSS".into())
    }
    fn cpu_ms(&self) -> Result<u64, String> {
        let stat = std::fs::read_to_string("/proc/self/stat").map_err(|e| e.to_string())?;
        // The fields after the command name (which may hold spaces) in parentheses.
        let after = stat
            .rsplit_once(')')
            .map(|(_, rest)| rest)
            .ok_or("odd /proc/self/stat")?;
        let fields: Vec<&str> = after.split_whitespace().collect();
        let ticks = |i: usize| fields.get(i).and_then(|f| f.parse::<u64>().ok());
        // utime and stime are fields 14 and 15 of the line, 12 and 13 after the name.
        let (Some(user), Some(system)) = (ticks(11), ticks(12)) else {
            return Err("/proc/self/stat has no CPU times".into());
        };
        let per_second = rustix::param::clock_ticks_per_second().max(1);
        Ok(user.saturating_add(system).saturating_mul(1000) / per_second)
    }
}

#[cfg(not(target_os = "linux"))]
impl Probe for System {
    fn memory_bytes(&self) -> Result<u64, String> {
        Err("memory is not measured on this system yet".into())
    }
    fn cpu_ms(&self) -> Result<u64, String> {
        Err("CPU is not measured on this system yet".into())
    }
}

/// CPU percent of one core between two readings of [`Probe::cpu_ms`].
pub fn cpu_percent(before_ms: u64, after_ms: u64, elapsed_ms: u64) -> Option<f64> {
    (elapsed_ms > 0).then(|| after_ms.saturating_sub(before_ms) as f64 * 100.0 / elapsed_ms as f64)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn this_box_is_measured_or_says_why() {
        let probe = System;
        match probe.memory_bytes() {
            Ok(bytes) => assert!(bytes > 0),
            Err(why) => assert!(!why.is_empty()),
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(probe.free_bytes(dir.path()).unwrap() > 0);
        assert!(probe.free_bytes(&dir.path().join("missing")).is_err());
        assert_eq!(cpu_percent(1000, 1500, 1000), Some(50.0));
        assert_eq!(cpu_percent(1000, 1500, 0), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_memory_and_cpu_are_read_from_proc() {
        let probe = System;
        assert!(probe.memory_bytes().unwrap() > 1024 * 1024);
        let before = probe.cpu_ms().unwrap();
        let mut x = 0_u64;
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(300) {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        assert!(probe.cpu_ms().unwrap() >= before);
    }
}
