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
/// One line on standard error that never panics, said through the one `kyubi_fs::say!`, for
/// crates that reach the file utility only through this one (the sandbox).
pub fn say(line: std::fmt::Arguments<'_>) {
    kyubi_fs::say!("{line}");
}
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
    /// What that protects, and what it does not, is said on [`Checked`].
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
    /// The pinned files are checked on this thread: a host on an async runtime uses
    /// [`Self::start`], which checks them on a blocking thread.
    pub fn spawn(spec: &ProcessSpec, permit: OwnedSemaphorePermit) -> io::Result<Self> {
        Self::spawn_held(spec, permit, Stdio::null(), Checked::hold(&spec.checked)?)
    }
    /// [`Self::spawn`] for a host on an async runtime: reading the pinned files (a whole
    /// package, the first time) runs on a blocking thread, never on the thread that serves
    /// the host's other work.
    ///
    /// # Errors
    /// A pinned file changed, or the program cannot start.
    pub async fn start(spec: &ProcessSpec, permit: OwnedSemaphorePermit) -> io::Result<Self> {
        let held = Self::check(spec).await?;
        Self::spawn_held(spec, permit, Stdio::null(), held)
    }
    /// [`Self::spawn_keeping`] for a host on an async runtime (see [`Self::start`]).
    ///
    /// # Errors
    /// A pinned file changed, or the program cannot start.
    pub async fn start_keeping(
        spec: &ProcessSpec,
        permit: OwnedSemaphorePermit,
        kept: NonZeroUsize,
    ) -> io::Result<(Self, ErrorTail)> {
        let held = Self::check(spec).await?;
        Ok(Self::keeping(
            Self::spawn_held(spec, permit, Stdio::piped(), held)?,
            kept,
        ))
    }
    /// Check the pinned files on a blocking thread.
    async fn check(spec: &ProcessSpec) -> io::Result<Checked> {
        if spec.checked.is_empty() {
            return Checked::hold(&[]);
        }
        let pins = spec.checked.clone();
        tokio::task::spawn_blocking(move || Checked::hold(&pins))
            .await
            .map_err(|_| io::Error::other("the start check did not finish"))?
    }
    /// The start itself, with the checked files held until it returns.
    fn spawn_held(
        spec: &ProcessSpec,
        permit: OwnedSemaphorePermit,
        stderr: Stdio,
        held: Checked,
    ) -> io::Result<Self> {
        if !spec.executable.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "absolute executable required",
            ));
        }
        let mut command = held.command(&spec.executable)?;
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
        let held = Checked::hold(&spec.checked)?;
        Ok(Self::keeping(
            Self::spawn_held(spec, permit, Stdio::piped(), held)?,
            kept,
        ))
    }
    /// Keep the last `kept` bytes of a started child's error output.
    fn keeping(mut child: Self, kept: NonZeroUsize) -> (Self, ErrorTail) {
        let (end, ended) = tokio::sync::watch::channel(false);
        let tail = ErrorTail {
            kept,
            bytes: std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            ended,
        };
        if let Some(mut stderr) = child.child.as_mut().and_then(|child| child.stderr.take()) {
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
        (child, tail)
    }
    /// Borrow the child for bounded protocol-specific pipe I/O or exit collection.
    pub fn get(&mut self) -> io::Result<&mut tokio::process::Child> {
        self.child
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "child unavailable"))
    }
}
/// The reviewed files of one start, checked now and held open until the start returns: the
/// one place every start of a package checks its bytes ([`ManagedChild`], and hosts that start
/// a package by other means).
///
/// Threat model: the attacker is anyone who cannot write the Kyubi state folder (the package
/// store, written owner-only for the account Kyubi runs as) or the runtime's own folder;
/// whoever can write those is trusted. A runtime's other files (libjvm, modules, DLLs) are not
/// pinned, only its executable.
///
/// What this protects, exactly. Every pinned file holds the reviewed bytes at the moment of
/// the start, however long after resolution it comes (a restart included). The program that
/// starts is the reviewed file, never what its name points to now: a runtime reviewed through a
/// link (`/usr/bin/java`) or a linked folder is pinned by the real file, and that real path is
/// started (the link name is kept only as the program's own name, on Unix), so re-pointing the
/// link after review starts nothing new. A start whose program is none of the pinned files is
/// refused. On Windows nobody can write, rename or delete a held file, so the image is the
/// checked bytes. On Linux a native executable starts from the checked open file
/// (`/proc/self/fd`), so a file renamed over its path after the check never runs; when `/proc`
/// is missing that start is refused (this path has no test: the test machines have `/proc`).
///
/// Not covered: files the program opens after it started (a runtime's jar or script, a library
/// it loads, its data) were checked right before the start and are then no longer held; on
/// Linux a script starts by its real path after the check (its interpreter reopens it by name);
/// on Linux and macOS a write into the same file by someone allowed to write the package's
/// files (only a rename over it is caught); on macOS every program starts by its real path
/// after the check, so a rename in that instant is not caught; a folder on the real path
/// renamed after the check, except on Windows while held. A pinned file is read whole the first time
/// and again only once evidence that it is unchanged fails, or while its last change is younger
/// than a timestamp tick (see kyubi_fs::PinnedFile): the restarts of one host, which keep their
/// pins, read an unchanged package once. A new resolution (the scanner resolves its package for
/// each file it scans) starts with new pins and reads the package again.
pub struct Checked {
    held: Vec<(kyubi_fs::PinnedFile, std::fs::File)>,
}

impl Checked {
    /// Check every pin and hold it open.
    ///
    /// # Errors
    /// A pinned file is missing, a link, not a regular file, or its bytes changed.
    pub fn hold(pins: &[kyubi_fs::PinnedFile]) -> io::Result<Self> {
        let held = pins
            .iter()
            .map(|pin| pin.open().map(|file| (pin.clone(), file)))
            .collect::<io::Result<Vec<_>>>()
            .map_err(|error| io::Error::new(error.kind(), "a program file changed since review"))?;
        Ok(Self { held })
    }

    /// The held file that `executable` names: by its reviewed path or the name it was
    /// reviewed by. Never by where that name points now.
    fn image(
        &self,
        executable: &std::path::Path,
    ) -> Option<&(kyubi_fs::PinnedFile, std::fs::File)> {
        self.held
            .iter()
            .find(|(pin, _)| pin.path == executable || pin.named.as_deref() == Some(executable))
    }

    /// What to hand the operating system to start `executable`: the reviewed file itself (on
    /// Linux a native image from its open descriptor, elsewhere its real path). With nothing
    /// pinned, `executable` as given (a program that is not a package).
    ///
    /// # Errors
    /// Files are pinned and `executable` is none of them, or on Linux a held native image
    /// cannot be started from its descriptor (no `/proc`): the start is refused rather than
    /// made unchecked.
    pub fn program(&self, executable: &std::path::Path) -> io::Result<PathBuf> {
        if self.held.is_empty() {
            return Ok(executable.to_owned());
        }
        let Some((pin, file)) = self.image(executable) else {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the program to start is none of the reviewed files",
            ));
        };
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::FileExt};
            let mut magic = [0_u8; 4];
            // A script's interpreter reopens its file by name after the descriptor is closed
            // on exec, so only a native image starts from the descriptor.
            if file.read_exact_at(&mut magic, 0).is_ok() && &magic == b"\x7fELF" {
                let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
                if !path.exists() {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "the checked program cannot be started from its open file (no /proc)",
                    ));
                }
                return Ok(path);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = file;
        Ok(pin.path.clone())
    }

    /// A command that starts `executable` from what was checked, keeping the name it was
    /// started by as the program's own name on Unix (some runtimes find their files from it).
    ///
    /// # Errors
    /// As [`Self::program`].
    pub fn command(&self, executable: &std::path::Path) -> io::Result<tokio::process::Command> {
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut command = tokio::process::Command::new(self.program(executable)?);
        #[cfg(unix)]
        command.arg0(executable);
        Ok(command)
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

    /// Put bytes at path by rename, as a replacement is made (on Windows a checked file
    /// refuses a writer into it).
    /// The replacement keeps the replaced file's permissions (an executable stays one: on Unix a
    /// fresh file is not).
    fn swap(path: &std::path::Path, bytes: &[u8]) {
        let beside = path.with_extension("swap");
        std::fs::write(&beside, bytes).unwrap();
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&beside, meta.permissions()).unwrap();
        }
        std::fs::rename(&beside, path).unwrap();
    }

    /// A memo whose clock shows the file as written long ago (a fresh file is not trusted for a
    /// timestamp tick; waiting for one would be a clock in the test).
    fn long_ago() -> kyubi_fs::Memo {
        kyubi_fs::Memo::clocked(|| std::time::SystemTime::now() + std::time::Duration::from_secs(5))
    }

    /// The read size these tests check with (the store's shipped copy size).
    const CHUNK: NonZeroUsize = NonZeroUsize::new(64 * 1024).unwrap();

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
            CHUNK,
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
        let mut owned = ManagedChild::start(spec, admission.acquire().unwrap()).await?;
        let output = owned.child.take().unwrap().wait_with_output().await?;
        assert!(output.status.success());
        Ok(String::from_utf8(output.stdout).unwrap())
    }

    #[test]
    fn every_start_checks_the_reviewed_bytes_again() {
        let (_dir, program, bytes, mut pin) = reviewed_copy();
        pin.memo = long_ago();
        let spec = probe(&program, vec![pin]);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let said = start(&spec, &admission).await.unwrap();
                assert!(said.contains(&format!("ARGV0={}", program.display())));
                // A restart of an unchanged program does not read it again.
                for _ in 0..3 {
                    start(&spec, &admission).await.unwrap();
                }
                assert_eq!(spec.checked[0].reads(), 1);
                // Swapped after review and before the next start: refused, nothing runs.
                swap(&program, b"not the reviewed program");
                let refused = start(&spec, &admission).await.unwrap_err();
                assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
                assert_eq!(admission.available(), 1, "a refused start keeps no slot");
                // A restart checks again rather than trusting an earlier answer.
                swap(&program, &bytes);
                assert!(start(&spec, &admission).await.is_ok());
                std::fs::remove_file(&program).unwrap();
                assert!(start(&spec, &admission).await.is_err());
            });
    }

    /// The file is swapped after the start's check and before the spawn, through the real
    /// start: on Linux the reviewed image runs anyway (it starts from the checked open file);
    /// on Windows the swap itself is refused while the start holds the file; elsewhere it
    /// starts by path, so only the check before it is claimed.
    #[test]
    fn a_swap_between_the_check_and_the_spawn_never_runs_the_swapped_program() {
        let (dir, program, _, pin) = reviewed_copy();
        let spec = probe(&program, vec![pin]);
        let swapped = dir.path().join("swapped");
        std::fs::write(&swapped, b"#!/bin/sh\necho SWAPPED\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&swapped, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let renamed = std::sync::Mutex::new(None);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let held = Checked::hold(&spec.checked).unwrap();
                *renamed.lock().unwrap() = Some(std::fs::rename(&swapped, &program).is_ok());
                let started = ManagedChild::spawn_held(
                    &spec,
                    admission.acquire().unwrap(),
                    Stdio::null(),
                    held,
                );
                let renamed = renamed.lock().unwrap().unwrap();
                // Windows refuses the swap while the start holds the file; Unix allows it.
                assert_eq!(renamed, cfg!(unix));
                let output = started
                    .unwrap()
                    .child
                    .take()
                    .unwrap()
                    .wait_with_output()
                    .await
                    .unwrap();
                let said = String::from_utf8(output.stdout).unwrap();
                if cfg!(target_os = "macos") {
                    // macOS starts by path after the check: the swap in that instant runs.
                    // Said plainly in the docs; this test keeps the claim honest.
                    assert!(said.contains("SWAPPED"), "{said}");
                } else {
                    assert!(
                        said.contains(&format!("ARGV0={}", program.display())),
                        "{said}"
                    );
                    assert!(!said.contains("SWAPPED"));
                }
            });
    }

    /// A runtime reviewed through a link, the link re-pointed after review: the start runs the
    /// reviewed file (by its real path, or on Linux its open file), never the new target.
    #[test]
    fn a_link_re_pointed_after_review_starts_the_reviewed_file() {
        let (dir, real, _, _) = reviewed_copy();
        let link = dir
            .path()
            .join(format!("runtime-link{}", std::env::consts::EXE_SUFFIX));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            eprintln!("SKIPPED: this Windows account cannot make links");
            return;
        }
        let bytes = std::fs::read(&real).unwrap().len();
        let reviewed =
            kyubi_fs::PinnedFile::reviewed(real.clone(), NonZeroUsize::new(bytes).unwrap(), CHUNK)
                .unwrap();
        let pin =
            kyubi_fs::PinnedFile::resolved(&link, reviewed.sha256, reviewed.limit, CHUNK).unwrap();
        assert_eq!(pin.named.as_deref(), Some(link.as_path()));
        let spec = probe(&link, vec![pin]);
        // Re-point the link at another program.
        let other = dir.path().join("other");
        std::fs::write(&other, b"#!/bin/sh\necho SWAPPED\n").unwrap();
        std::fs::remove_file(&link).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::os::unix::fs::symlink(&other, &link).unwrap();
        }
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&other, &link).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let said = start(&spec, &admission).await.unwrap();
                assert!(said.contains("ARGV0="), "the reviewed program ran: {said}");
                assert!(!said.contains("SWAPPED"));
            });
    }

    /// The scanner holds its package once per scanned file: a thousand files, one read.
    #[test]
    fn a_thousand_checks_of_an_unchanged_package_read_it_once() {
        let (_dir, _program, _, mut pin) = reviewed_copy();
        pin.memo = long_ago();
        for _ in 0..1_000 {
            drop(Checked::hold(std::slice::from_ref(&pin)).unwrap());
        }
        assert_eq!(pin.reads(), 1);
    }
    #[test]
    fn a_start_whose_program_is_none_of_the_reviewed_files_is_refused() {
        let (_dir, program, _, pin) = reviewed_copy();
        let mut spec = probe(&program, vec![pin]);
        spec.executable = std::env::current_exe().unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let admission = Admission::new(1.try_into().unwrap()).unwrap();
                let refused = start(&spec, &admission).await.unwrap_err();
                assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
            });
    }
    /// What a start pays to check a package: the check covers every pinned byte (a change in
    /// the last one is refused, a larger file is refused). The time is printed: it grows with
    /// the package's size, not with the number of starts before.
    #[test]
    fn the_check_covers_every_pinned_byte_at_each_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large-package-file");
        let bytes = 32 * 1024 * 1024;
        std::fs::write(&path, vec![7_u8; bytes]).unwrap();
        let pin =
            kyubi_fs::PinnedFile::reviewed(path.clone(), NonZeroUsize::new(bytes).unwrap(), CHUNK)
                .unwrap();
        let started = std::time::Instant::now();
        drop(Checked::hold(std::slice::from_ref(&pin)).unwrap());
        eprintln!(
            "checking {bytes} pinned bytes took {:?} (debug build)",
            started.elapsed()
        );
        let mut grown = pin.clone();
        grown.limit = NonZeroUsize::new(bytes - 1).unwrap();
        assert!(
            Checked::hold(&[grown]).is_err(),
            "a larger file than reviewed is refused"
        );
        let mut last = vec![7_u8; bytes];
        last[bytes - 1] = 8;
        swap(&path, &last);
        assert!(Checked::hold(&[pin]).is_err(), "the last byte is covered");
    }
}

pub mod data;

/// Current runtime supervision, independent of retained inspection snapshots.
pub mod health;
