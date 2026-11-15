//! Child lifecycle infrastructure. No source/business semantics, shell or OS sandbox.
use std::io::Write;
use std::{
    collections::BTreeMap, ffi::OsString, io, num::NonZeroUsize, path::PathBuf, process::Stdio,
    sync::Arc,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub mod json;
mod storage;
pub use storage::fingerprint_directory;

/// Serialize a protocol document under its captured encoded-output byte limit.
/// Shares the existing business wire serializer with the source host; allocator
/// capacity and serializer overhead are not represented as payload bytes.
pub fn encode_bounded<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut output = encoded(value, limit, false)?;
    Ok(std::mem::take(&mut *output))
}

fn encoded<T: serde::Serialize>(
    value: &T,
    limit: usize,
    newline: bool,
) -> Result<zeroize::Zeroizing<Vec<u8>>, serde_json::Error> {
    struct BoundedOutput {
        bytes: zeroize::Zeroizing<Vec<u8>>,
        limit: usize,
    }
    impl Write for BoundedOutput {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("protocol byte budget"));
            }
            let needed = self.bytes.len() + bytes.len();
            if needed > self.bytes.capacity() {
                // Clear the old allocation on growth rather than freeing a secret-bearing realloc.
                let capacity = needed
                    .max(self.bytes.capacity().saturating_mul(2))
                    .min(self.limit);
                let mut grown = zeroize::Zeroizing::new(Vec::with_capacity(capacity));
                grown.extend_from_slice(&self.bytes);
                self.bytes = grown;
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = BoundedOutput {
        bytes: zeroize::Zeroizing::new(Vec::new()),
        limit: limit.saturating_sub(usize::from(newline)),
    };
    serde_json::to_writer(&mut writer, value)?;
    if newline {
        writer.limit = limit;
        writer.write_all(b"\n").map_err(serde_json::Error::io)?;
    }
    Ok(writer.bytes)
}

/// Private-frame counterpart including LF: clears partial, successful, and cancelled buffers.
pub fn encode_private<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, serde_json::Error> {
    encoded(value, limit, true)
}

/// Reviewed launch specification; inbound data never supplies a shell command.
#[derive(Clone)]
pub struct ProcessSpec {
    /// Explicit absolute executable or runtime path.
    pub executable: PathBuf,
    /// Fixed reviewed arguments, without shell expansion.
    pub arguments: Vec<OsString>,
    /// Explicit child environment; ambient credentials and proxies are cleared.
    /// Windows SystemRoot is retained when not explicitly supplied.
    pub environment: BTreeMap<OsString, OsString>,
}

/// Admission errors contain no executable, parameters or child output.
#[derive(Debug, thiserror::Error)]
pub enum AdmissionError {
    /// Capacity cannot be represented by the runtime semaphore.
    #[error("invalid process admission capacity")]
    Configuration,
    /// All slots are occupied; callers must not enqueue unbounded pending spawns.
    #[error("process capacity reached")]
    Busy,
}

/// Shared mechanism for immediate admission; a killed child retains its slot until reaped.
pub struct Admission(Arc<Semaphore>);
impl Admission {
    /// Capture an explicitly configured nonzero child capacity.
    pub fn new(capacity: NonZeroUsize) -> Result<Self, AdmissionError> {
        if capacity.get() > Semaphore::MAX_PERMITS {
            return Err(AdmissionError::Configuration);
        }
        Ok(Self(Arc::new(Semaphore::new(capacity.get()))))
    }
    /// Refuse excess work rather than queueing it.
    pub fn acquire(&self) -> Result<OwnedSemaphorePermit, AdmissionError> {
        self.0
            .clone()
            .try_acquire_owned()
            .map_err(|_| AdmissionError::Busy)
    }
    /// Slots free after all preceding children have actually exited.
    pub fn available(&self) -> usize {
        self.0.available_permits()
    }
}

/// Immediate-child ownership shared by one-shot business and long-lived source hosts.
/// This does not contain descendants or establish an operating-system sandbox.
pub struct ManagedChild {
    child: Option<tokio::process::Child>,
    permit: Option<OwnedSemaphorePermit>,
}
impl ManagedChild {
    /// Spawn reviewed code with explicit environment and piped stdin/stdout.
    /// Stderr is discarded so vendor diagnostics cannot leak into operator logs.
    pub fn spawn(spec: &ProcessSpec, permit: OwnedSemaphorePermit) -> io::Result<Self> {
        if !spec.executable.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "absolute executable required",
            ));
        }
        // Preserve the reviewed executable spelling. Some runtimes derive their
        // resource location from the launch name; artifact resolution owns normalization.
        let mut command = tokio::process::Command::new(&spec.executable);
        command
            .args(&spec.arguments)
            .env_clear()
            .envs(&spec.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            // Win32 CREATE_NO_WINDOW is an immutable API flag, not operating policy.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
            if !spec
                .environment
                .keys()
                .any(|key| key.to_string_lossy().eq_ignore_ascii_case("SystemRoot"))
                && let Some(root) = std::env::var_os("SystemRoot")
            {
                command.env("SystemRoot", root);
            }
        }
        Ok(Self {
            child: Some(command.spawn()?),
            permit: Some(permit),
        })
    }
    /// Borrow the child for bounded protocol-specific pipe I/O or exit collection.
    pub fn get(&mut self) -> io::Result<&mut tokio::process::Child> {
        self.child
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "child unavailable"))
    }
}
impl Drop for ManagedChild {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if child.try_wait().is_ok_and(|status| status.is_some()) {
            return;
        }
        let _ = child.start_kill();
        let permit = self.permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = child.wait().await;
                drop(permit);
            });
        }
        // Outside a runtime, kill_on_drop remains the final immediate-child safeguard.
    }
}

#[cfg(test)]
mod launch_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn launch_path_child() {
        if std::env::var_os("KYUBI_LAUNCH_PROBE").is_some() {
            println!("ARGV0={}", std::env::args().next().unwrap());
        }
    }

    #[test]
    fn child_receives_the_reviewed_executable_spelling() {
        let program = std::env::current_exe().unwrap();
        let name = program.to_string_lossy();
        // A registered ordinary Windows path must remain ordinary. This is a
        // launch contract, independently of which runtime uses its resource path.
        let program = PathBuf::from(name.strip_prefix(r"\\?\").unwrap_or(name.as_ref()));
        let spec = ProcessSpec {
            executable: program.clone(),
            arguments: vec![
                "--exact".into(),
                "launch_tests::launch_path_child".into(),
                "--nocapture".into(),
            ],
            environment: BTreeMap::from([("KYUBI_LAUNCH_PROBE".into(), "1".into())]),
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let mut owned = ManagedChild::spawn(&spec, admission.acquire().unwrap()).unwrap();
                let output = owned
                    .child
                    .take()
                    .unwrap()
                    .wait_with_output()
                    .await
                    .unwrap();
                assert!(output.status.success());
                assert!(
                    String::from_utf8(output.stdout)
                        .unwrap()
                        .contains(&format!("ARGV0={}", program.display()))
                );
            });
    }
}

pub mod data;
