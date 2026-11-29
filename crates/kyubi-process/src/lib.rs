//! Child lifecycle infrastructure. No source/business semantics, shell or OS sandbox.
use std::io::Write;
use std::{
    collections::BTreeMap, ffi::OsString, io, num::NonZeroUsize, path::PathBuf, process::Stdio,
    sync::Arc,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub mod framing;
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
    /// Reviewed files (the program and what it loads) checked again right before every
    /// start, however long after review the start comes; a changed one refuses the start.
    /// They are held open across the start: on Windows nobody can change them meanwhile, and
    /// on Linux a native executable among them starts from the checked open file itself.
    pub checked: Vec<kyubi_fs::PinnedFile>,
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

/// Marks the error output ended when the reader stops, however it stops.
struct Ended(tokio::sync::watch::Sender<bool>);
impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

/// The last bytes a child wrote to its error output, bounded by the caller's setting.
#[derive(Debug, Clone)]
pub struct ErrorTail {
    kept: NonZeroUsize,
    bytes: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<u8>>>,
    /// True once the error output has ended (the child and anything it left closed it).
    ended: tokio::sync::watch::Receiver<bool>,
}
impl ErrorTail {
    /// Once everything the child wrote to its error output has been kept: its exit comes
    /// before the reader has taken the last bytes, so a caller that shows what a stopped child
    /// said waits for this, not for the exit alone.
    pub async fn ended(&self) {
        let mut ended = self.ended.clone();
        let _ = ended.wait_for(|ended| *ended).await;
    }

    /// The kept bytes as one line of text: invalid UTF-8 replaced, control characters
    /// turned into spaces, surrounding space trimmed. Never longer than the setting.
    pub fn text(&self) -> String {
        let Ok(bytes) = self.bytes.lock() else {
            return String::new();
        };
        let (front, back) = bytes.as_slices();
        let mut raw = Vec::with_capacity(front.len() + back.len());
        raw.extend_from_slice(front);
        raw.extend_from_slice(back);
        let text: String = String::from_utf8_lossy(&raw)
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let text = text.trim();
        let mut start = text.len().saturating_sub(self.kept.get());
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text[start..].to_string()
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
        Self::spawn_with(spec, permit, Stdio::null())
    }
    fn spawn_with(
        spec: &ProcessSpec,
        permit: OwnedSemaphorePermit,
        stderr: Stdio,
    ) -> io::Result<Self> {
        if !spec.executable.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "absolute executable required",
            ));
        }
        // Held until the start returns, so what was checked is what starts.
        let held = spec
            .checked
            .iter()
            .map(|pin| pin.open().map(|file| (pin, file)))
            .collect::<io::Result<Vec<_>>>()
            .map_err(|error| io::Error::new(error.kind(), "a program file changed since review"))?;
        #[cfg(target_os = "linux")]
        let program =
            held_image(&spec.executable, &held).unwrap_or_else(|| spec.executable.clone());
        #[cfg(not(target_os = "linux"))]
        let program = spec.executable.clone();
        // Preserve the reviewed executable spelling. Some runtimes derive their
        // resource location from the launch name; artifact resolution owns normalization.
        let mut command = tokio::process::Command::new(&program);
        #[cfg(unix)]
        command.arg0(&spec.executable);
        command
            .args(&spec.arguments)
            .env_clear()
            .envs(&spec.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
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
        let child = command.spawn()?;
        drop(held);
        Ok(Self {
            child: Some(child),
            permit: Some(permit),
        })
    }
    /// Like `spawn`, but the child's error output is read all the time and only its last
    /// `kept` bytes are kept, so a package that writes without end can neither block on a
    /// full pipe nor grow memory. The caller decides what of it may be shown.
    pub fn spawn_keeping(
        spec: &ProcessSpec,
        permit: OwnedSemaphorePermit,
        kept: NonZeroUsize,
    ) -> io::Result<(Self, ErrorTail)> {
        let mut child = Self::spawn_with(spec, permit, Stdio::piped())?;
        let (end, ended) = tokio::sync::watch::channel(false);
        let tail = ErrorTail {
            kept,
            bytes: std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            ended,
        };
        if let Some(mut stderr) = child.get()?.stderr.take() {
            let bytes = tail.bytes.clone();
            tokio::spawn(async move {
                // Dropped (ended) however the reading stops.
                let _end = Ended(end);
                use tokio::io::AsyncReadExt;
                let mut buffer = [0_u8; 8192];
                while let Ok(read) = stderr.read(&mut buffer).await {
                    if read == 0 {
                        break;
                    }
                    let Ok(mut kept_bytes) = bytes.lock() else {
                        break;
                    };
                    kept_bytes.extend(&buffer[..read]);
                    let excess = kept_bytes.len().saturating_sub(kept.get());
                    kept_bytes.drain(..excess);
                }
            });
        }
        Ok((child, tail))
    }
    /// Borrow the child for bounded protocol-specific pipe I/O or exit collection.
    pub fn get(&mut self) -> io::Result<&mut tokio::process::Child> {
        self.child
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "child unavailable"))
    }
}
/// The checked open executable as a path the kernel starts from the descriptor itself
/// (Linux `/proc/self/fd`), so a file put at the reviewed path after the check never runs.
/// A script's interpreter reopens its file by name after the descriptor is closed on exec,
/// so only a native image starts this way; a script, or no `/proc`, starts by path after the
/// same check.
#[cfg(target_os = "linux")]
fn held_image(
    executable: &std::path::Path,
    held: &[(&kyubi_fs::PinnedFile, std::fs::File)],
) -> Option<PathBuf> {
    use std::os::{fd::AsRawFd, unix::fs::FileExt};
    let (_, file) = held.iter().find(|(pin, _)| pin.path == executable)?;
    let mut magic = [0_u8; 4];
    file.read_exact_at(&mut magic, 0).ok()?;
    if &magic != b"\x7fELF" {
        return None;
    }
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    path.exists().then_some(path)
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
            checked: Vec::new(),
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

    /// A reviewed copy of this test program, pinned to its bytes.
    fn reviewed_copy() -> (tempfile::TempDir, PathBuf, Vec<u8>, kyubi_fs::PinnedFile) {
        let dir = tempfile::tempdir().unwrap();
        let program = dir
            .path()
            .join(format!("program{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let bytes = std::fs::read(&program).unwrap();
        let pin = kyubi_fs::PinnedFile::reviewed(
            program.clone(),
            NonZeroUsize::new(bytes.len()).unwrap(),
        )
        .unwrap();
        (dir, program, bytes, pin)
    }

    fn probe(program: &std::path::Path, checked: Vec<kyubi_fs::PinnedFile>) -> ProcessSpec {
        ProcessSpec {
            executable: program.to_owned(),
            arguments: vec![
                "--exact".into(),
                "launch_tests::launch_path_child".into(),
                "--nocapture".into(),
            ],
            environment: BTreeMap::from([("KYUBI_LAUNCH_PROBE".into(), "1".into())]),
            checked,
        }
    }

    async fn start(spec: &ProcessSpec, admission: &Admission) -> io::Result<String> {
        let mut owned = ManagedChild::spawn(spec, admission.acquire().unwrap())?;
        let output = owned.child.take().unwrap().wait_with_output().await?;
        assert!(output.status.success());
        Ok(String::from_utf8(output.stdout).unwrap())
    }

    #[test]
    fn every_start_checks_the_reviewed_bytes_again() {
        let (_dir, program, bytes, pin) = reviewed_copy();
        let spec = probe(&program, vec![pin]);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let said = start(&spec, &admission).await.unwrap();
                assert!(said.contains(&format!("ARGV0={}", program.display())));
                // Swapped after review and before the next start: refused, nothing runs.
                std::fs::write(&program, b"not the reviewed program").unwrap();
                let refused = start(&spec, &admission).await.unwrap_err();
                assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
                assert_eq!(admission.available(), 1, "a refused start keeps no slot");
                // A restart checks again rather than trusting an earlier answer.
                std::fs::write(&program, &bytes).unwrap();
                assert!(start(&spec, &admission).await.is_ok());
                std::fs::remove_file(&program).unwrap();
                assert!(start(&spec, &admission).await.is_err());
            });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_starts_the_checked_open_file_not_what_is_put_at_its_path_later() {
        use std::os::unix::{fs::PermissionsExt, process::CommandExt};
        let (dir, program, _, pin) = reviewed_copy();
        let held = vec![(&pin, pin.open().unwrap())];
        let swapped = dir.path().join("swapped");
        std::fs::write(&swapped, b"#!/bin/sh\necho SWAPPED\n").unwrap();
        std::fs::set_permissions(&swapped, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::rename(&swapped, &program).unwrap();
        let image = held_image(&program, &held).unwrap();
        let output = std::process::Command::new(image)
            .arg0(&program)
            .args(probe(&program, Vec::new()).arguments)
            .env("KYUBI_LAUNCH_PROBE", "1")
            .output()
            .unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        assert!(said.contains(&format!("ARGV0={}", program.display())));
        assert!(!said.contains("SWAPPED"));
    }
}

pub mod data;

/// Current runtime supervision, independent of retained inspection snapshots.
pub mod health;
