//! The shared package runtime (refactor R3): what every package does outside its protocol.
//! A package declares itself as data ([`Package`]) and its `main` is one call to [`main`]:
//! `--package-manifest ARTIFACT DIGEST LENGTH` prints its manifest; otherwise the runtime is
//! built and the package serves; the outcome becomes the exit code and the package's own stop
//! line.
use std::future::Future;
use std::process::ExitCode;

/// How a package's runtime is built.
#[derive(Debug, Clone, Copy)]
pub enum Runtime {
    /// One thread.
    CurrentThread,
    /// Several threads, as many as the runtime chooses.
    MultiThread,
    /// Several threads, as many as the package's policy says (read only when it serves).
    Threads(fn() -> Result<usize, String>),
}

/// What a package says when it stops with an error.
#[derive(Debug, Clone, Copy)]
pub enum Stop {
    /// A fixed line; the cause is withheld.
    Withheld(&'static str),
    /// The cause, after `prefix: ` (or alone when there is no prefix).
    Said(Option<&'static str>),
}

/// A package, as data.
pub struct Package<M, S> {
    /// Its manifest for an artifact, its digest and its length in bytes.
    pub manifest: fn(String, String, u64) -> Result<M, String>,
    /// How its runtime is built.
    pub runtime: Runtime,
    /// What it says when it stops with an error.
    pub stop: Stop,
    /// It serves with its arguments (the program's, without the program name).
    pub serve: S,
}

/// The package's whole life: the manifest flag, or its runtime and serve; the exit code.
pub fn main<M, S, F>(package: Package<M, S>) -> ExitCode
where
    M: serde::Serialize,
    S: FnOnce(Vec<String>) -> F,
    F: Future<Output = Result<(), String>>,
{
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stop = package.stop;
    match run(package, args, &mut std::io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", stop_line(stop, &error));
            ExitCode::FAILURE
        }
    }
}

/// The line a package prints when it stops with `error`.
pub fn stop_line(stop: Stop, error: &str) -> String {
    match stop {
        Stop::Withheld(line) => line.to_owned(),
        Stop::Said(Some(prefix)) => format!("{prefix}: {error}"),
        Stop::Said(None) => error.to_owned(),
    }
}

/// [`main`] without the process: the arguments given, the manifest written to `out`.
///
/// # Errors
/// The manifest arguments are wrong, the manifest or the runtime cannot be made, or the
/// package stops with an error.
pub fn run<M, S, F>(
    package: Package<M, S>,
    args: Vec<String>,
    out: &mut dyn std::io::Write,
) -> Result<(), String>
where
    M: serde::Serialize,
    S: FnOnce(Vec<String>) -> F,
    F: Future<Output = Result<(), String>>,
{
    if args.first().is_some_and(|arg| arg == "--package-manifest") {
        let [_, artifact, digest, length] = args.as_slice() else {
            return Err("Expected artifact, fingerprint and length".into());
        };
        let length = length.parse().map_err(|_| "Invalid length")?;
        let manifest = (package.manifest)(artifact.clone(), digest.clone(), length)?;
        let text = toml::to_string(&manifest).map_err(|e| e.to_string())?;
        return write!(out, "{text}").map_err(|e| e.to_string());
    }
    let mut builder = match package.runtime {
        Runtime::CurrentThread => tokio::runtime::Builder::new_current_thread(),
        Runtime::MultiThread => tokio::runtime::Builder::new_multi_thread(),
        Runtime::Threads(threads) => {
            let threads = threads()?;
            let mut builder = tokio::runtime::Builder::new_multi_thread();
            builder.worker_threads(threads);
            builder
        }
    };
    builder
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on((package.serve)(args))
}

#[cfg(test)]
mod tests;
