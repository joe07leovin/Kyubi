//! Untrusted documents (workbooks, uploads) are parsed in a separate child process that
//! confines itself before it reads a byte: on Linux it can open no socket of any kind (a seccomp
//! filter refuses every socket call), cannot gain privileges, and has bounded memory, CPU time
//! and open files. The parent hands it the bytes on its input, with a cleared environment, and
//! takes back only the parsed result, bounded in size and time. A child that crashes, overruns
//! or answers too much is an error; nothing it held reaches the engine.
//!
//! The child is the same program started with [`CHILD_ARGUMENT`] and a task name; the program
//! calls [`child`] for it before anything else.
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The first argument that starts a program as a confined parser.
pub const CHILD_ARGUMENT: &str = "--sandboxed-parse";

/// Bounds of one confined parse (sandbox.toml).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Most bytes handed to the child.
    pub input_bytes: usize,
    /// Most bytes the child may answer.
    pub output_bytes: usize,
    /// Address space of the child (Linux), bytes.
    pub memory_bytes: u64,
    /// CPU seconds of the child (Linux).
    pub cpu_seconds: u64,
    /// Wall-clock time before the child is stopped, ms.
    pub timeout_ms: u64,
}

impl Limits {
    /// The shipped bounds.
    ///
    /// # Errors
    /// The shipped file is not valid.
    pub fn shipped() -> Result<Self, Error> {
        kyubi_process::data::toml("sandbox.toml", include_str!("../sandbox.toml"))
            .map_err(|_| Error::Settings)
    }
}

/// Why a confined parse gave no result.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The shipped bounds are not valid.
    #[error("the sandbox settings are not valid")]
    Settings,
    /// The document is larger than the child may be given.
    #[error("the document is larger than {0} bytes")]
    TooLarge(usize),
    /// The child could not be started or talked to.
    #[error("the parser process could not be started")]
    Start,
    /// The child did not answer in time and was stopped.
    #[error("the parser took longer than {0} ms and was stopped")]
    Timeout(u64),
    /// The child answered more than it may.
    #[error("the parser answered more than {0} bytes")]
    TooMuch(usize),
    /// The child failed: it refused the document, crashed or hit a bound.
    #[error("the document could not be parsed: {0}")]
    Refused(String),
    /// This system cannot confine a parser.
    #[error("this system cannot confine a parser: {0}")]
    Unconfined(&'static str),
}

/// Parse `input` in a confined child of `program` running `task`; returns what it wrote.
///
/// # Errors
/// See [`Error`]: the child is stopped and nothing it held is kept.
pub fn run(program: &Path, task: &str, input: &[u8], limits: Limits) -> Result<Vec<u8>, Error> {
    run_with(
        program,
        &[CHILD_ARGUMENT.into(), task.into()],
        &[],
        input,
        limits,
    )
}

/// Run `program` with exactly `args` and `env` (nothing inherited), `input` on its standard
/// input; returns what it wrote, within the same bounds as [`run`]. For a package started for
/// one file (a scanner); it confines itself or not, as its contract says.
///
/// # Errors
/// As [`run`].
pub fn run_with(
    program: &Path,
    args: &[std::ffi::OsString],
    env: &[(std::ffi::OsString, std::ffi::OsString)],
    input: &[u8],
    limits: Limits,
) -> Result<Vec<u8>, Error> {
    if input.len() > limits.input_bytes {
        return Err(Error::TooLarge(limits.input_bytes));
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)));
    // Windows sockets do not start without SystemRoot (Winsock fails with an uncategorized
    // error); it names the Windows folder only, nothing of the person's.
    #[cfg(windows)]
    if !env
        .iter()
        .any(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("SystemRoot"))
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        command.env("SystemRoot", root);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Start)?;
    let mut stdin = child.stdin.take().ok_or(Error::Start)?;
    let mut stdout = child.stdout.take().ok_or(Error::Start)?;
    let mut stderr = child.stderr.take().ok_or(Error::Start)?;
    let bytes = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
    let cap = limits.output_bytes;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let read = (&mut stdout).take(cap as u64 + 1).read_to_end(&mut out);
        read.map(|_| out)
    });
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = (&mut stderr).take(4096).read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + Duration::from_millis(limits.timeout_ms);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| Error::Start)? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Timeout(limits.timeout_ms));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = writer.join();
    let out = reader
        .join()
        .map_err(|_| Error::Start)?
        .map_err(|_| Error::Start)?;
    let said = errors.join().unwrap_or_default();
    if out.len() > cap {
        return Err(Error::TooMuch(cap));
    }
    if !status.success() {
        let said = said
            .lines()
            .last()
            .unwrap_or("it stopped")
            .trim()
            .to_owned();
        return Err(Error::Refused(said));
    }
    Ok(out)
}

/// The child's side: confine this process, read the document from standard input, parse it
/// with `parse` and write the result to standard output. Returns the process exit code.
pub fn child(limits: Limits, parse: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>) -> i32 {
    if let Err(error) = confine(limits) {
        {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "{error}");
        }
        return 3;
    }
    let mut input = Vec::new();
    if std::io::stdin()
        .take(limits.input_bytes as u64 + 1)
        .read_to_end(&mut input)
        .is_err()
        || input.len() > limits.input_bytes
    {
        {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "the document could not be read");
        }
        return 2;
    }
    match parse(&input) {
        Ok(out) => {
            if std::io::stdout()
                .write_all(&out)
                .and_then(|()| std::io::stdout().flush())
                .is_err()
            {
                return 2;
            }
            0
        }
        Err(reason) => {
            {
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr(), "{}", reason.replace(['\r', '\n'], " "));
            }
            1
        }
    }
}

/// Confine the calling process: no network, no new privileges, bounded resources.
///
/// # Errors
/// The system refused a confinement step, or cannot confine at all.
#[cfg(target_os = "linux")]
pub fn confine(limits: Limits) -> Result<(), Error> {
    linux::confine(limits)
}

/// Confine the calling process. On this system no network confinement is available: the
/// child still runs separately, with a cleared environment and the parent's size and time
/// bounds, and this says so.
///
/// # Errors
/// Never; see [`confined`].
#[cfg(not(target_os = "linux"))]
pub fn confine(_limits: Limits) -> Result<(), Error> {
    Ok(())
}

/// Whether this system denies a confined parser the network.
pub const fn confined() -> bool {
    cfg!(target_os = "linux")
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Error, Limits};
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};
    use std::collections::BTreeMap;

    fn limit(resource: rustix::process::Resource, value: u64) -> Result<(), Error> {
        let bound = rustix::process::Rlimit {
            current: Some(value),
            maximum: Some(value),
        };
        rustix::process::setrlimit(resource, bound)
            .map_err(|_| Error::Unconfined("a resource limit was refused"))
    }

    pub(super) fn confine(limits: Limits) -> Result<(), Error> {
        use rustix::process::Resource;
        limit(Resource::As, limits.memory_bytes)?;
        limit(Resource::Cpu, limits.cpu_seconds)?;
        // Standard input, output and error, and a few for the runtime: no files to open.
        limit(Resource::Nofile, 16)?;
        // No socket of any kind: creating or pairing one fails with "permission denied".
        let denied = libc::EACCES as u32;
        let rules: BTreeMap<i64, Vec<seccompiler::SeccompRule>> = [
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept,
            libc::SYS_accept4,
            libc::SYS_sendto,
            libc::SYS_sendmsg,
            libc::SYS_recvfrom,
            libc::SYS_recvmsg,
        ]
        .into_iter()
        .map(|call| (call, vec![]))
        .collect();
        let arch = TargetArch::try_from(std::env::consts::ARCH)
            .map_err(|_| Error::Unconfined("this processor has no seccomp filter here"))?;
        let filter = SeccompFilter::new(
            rules,
            SeccompAction::Allow,
            SeccompAction::Errno(denied),
            arch,
        )
        .map_err(|_| Error::Unconfined("the seccomp filter could not be built"))?;
        let program: BpfProgram = filter
            .try_into()
            .map_err(|_| Error::Unconfined("the seccomp filter could not be compiled"))?;
        // apply_filter sets no-new-privileges first, then installs the filter.
        seccompiler::apply_filter(&program)
            .map_err(|_| Error::Unconfined("the seccomp filter was refused"))
    }
}
