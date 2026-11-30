//! `kyubi service`: Kyubi under the platform's service manager.
//!
//! Each service manager is one implementation of [`ServiceManager`], chosen by the program at
//! its composition root: the Windows service manager (the host runs `kyubi run` as a child and
//! asks it to stop the way Ctrl+C does, so a service stop and a person's Ctrl+C take one path;
//! its output goes to size-limited files), and systemd, whose unit the packages install. Names,
//! account and limits are data (service.toml).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde::Deserialize;

// The log files are written by the Windows host; their tests run everywhere.
mod launchd;
#[cfg_attr(not(windows), allow(dead_code))]
mod logs;
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

pub use launchd::{Launchctl, Launchd};

/// One platform's service manager: what `kyubi service install|uninstall|status|run` does there.
/// Paths reach it checked (absolute, bounded, no quote, control character or `..`).
pub trait ServiceManager {
    /// Register the service to start with the machine and run `kyubi run` with `config`.
    fn install(&self, settings: &Settings, config: &Path, logs: &Path) -> anyhow::Result<()>;
    /// Stop the service and remove its registration; data, settings and logs stay.
    fn uninstall(&self, settings: &Settings) -> anyhow::Result<()>;
    /// Say whether the service is registered and running.
    fn status(&self, settings: &Settings) -> anyhow::Result<()>;
    /// Run as the service (the service manager starts this, people do not).
    fn serve(&self, settings: Settings, config: PathBuf, logs: PathBuf) -> anyhow::Result<()>;
}

/// The Windows service manager.
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct WindowsService;

#[cfg(windows)]
impl ServiceManager for WindowsService {
    fn install(&self, settings: &Settings, config: &Path, logs: &Path) -> anyhow::Result<()> {
        windows::install(settings, config, logs)
    }
    fn uninstall(&self, settings: &Settings) -> anyhow::Result<()> {
        windows::uninstall(settings)
    }
    fn status(&self, settings: &Settings) -> anyhow::Result<()> {
        windows::status(settings)
    }
    fn serve(&self, settings: Settings, config: PathBuf, logs: PathBuf) -> anyhow::Result<()> {
        windows::serve(settings, config, logs)
    }
}

/// systemd: the packages install the unit; this command points there.
#[derive(Debug, Default)]
pub struct Systemd;

impl Systemd {
    fn elsewhere(settings: &Settings) -> anyhow::Result<()> {
        anyhow::bail!(
            "this command is for Windows; here the service is the systemd unit `{}.service` \
             that the .deb and .rpm install: use `systemctl start|stop|status {}`",
            settings.service.name,
            settings.service.name
        )
    }
}

impl ServiceManager for Systemd {
    fn install(&self, settings: &Settings, _: &Path, _: &Path) -> anyhow::Result<()> {
        Self::elsewhere(settings)
    }
    fn uninstall(&self, settings: &Settings) -> anyhow::Result<()> {
        Self::elsewhere(settings)
    }
    fn status(&self, settings: &Settings) -> anyhow::Result<()> {
        Self::elsewhere(settings)
    }
    fn serve(&self, settings: Settings, _: PathBuf, _: PathBuf) -> anyhow::Result<()> {
        Self::elsewhere(&settings)
    }
}

#[cfg(windows)]
use logs::RotatingLog;

/// The service host's settings: service.toml.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// How the service is registered and stopped.
    pub service: Service,
    /// Where and how much of Kyubi's own output is kept.
    pub logs: Logs,
    /// macOS: the LaunchDaemon's label, account and folders.
    pub launchd: Option<LaunchdSettings>,
}

/// How launchd knows Kyubi (macOS).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchdSettings {
    /// The daemon's label, its name to launchctl.
    pub label: String,
    /// The account it runs as.
    pub user: String,
    /// The folder of daemon files.
    pub daemons: String,
    /// The folder of newsyslog rotation files.
    pub newsyslog: String,
}

/// How the service is registered and stopped.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    /// The service's name in the service manager.
    pub name: String,
    /// The name people see.
    pub display_name: String,
    /// What the service is, as the service manager shows it.
    pub description: String,
    /// The account it runs as.
    pub account: String,
    /// How long a stop may take before the run is ended.
    pub stop_seconds: u64,
    /// Waits before each restart after a failure.
    pub restart_after_seconds: Vec<u64>,
    /// After how long without a failure the count starts again.
    pub reset_failures_after_seconds: u64,
    /// The longest path put on a service command line.
    pub max_path_chars: usize,
}

/// Where and how much of Kyubi's own output is kept.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Logs {
    /// The log file's name.
    pub file_name: String,
    /// The largest log file.
    pub file_bytes: u64,
    /// How many log files are kept.
    pub files: usize,
}

/// The smallest log file the host accepts: one read of the run's output must fit.
const SMALLEST_LOG_FILE: u64 = 64 * 1024;

impl Settings {
    /// The shipped settings.
    pub fn shipped() -> anyhow::Result<Self> {
        Self::parse(include_str!("../service.toml"))
    }

    fn parse(text: &str) -> anyhow::Result<Self> {
        let settings: Self = toml::from_str(text)?;
        let logs = &settings.logs;
        anyhow::ensure!(
            logs.file_bytes >= SMALLEST_LOG_FILE,
            "service.toml: logs.file_bytes must be at least {SMALLEST_LOG_FILE}"
        );
        anyhow::ensure!(
            logs.files >= 1,
            "service.toml: logs.files must be at least 1"
        );
        anyhow::ensure!(
            Path::new(&logs.file_name).file_name() == Some(logs.file_name.as_ref()),
            "service.toml: logs.file_name must be a plain file name"
        );
        anyhow::ensure!(
            !settings.service.name.is_empty() && settings.service.stop_seconds > 0,
            "service.toml: service.name and service.stop_seconds must be set"
        );
        if let Some(l) = &settings.launchd {
            let plain = |t: &str| {
                !t.is_empty()
                    && t.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            };
            anyhow::ensure!(
                plain(&l.label) && plain(&l.user),
                "service.toml: launchd.label and launchd.user must be plain names"
            );
            anyhow::ensure!(
                l.daemons.starts_with('/') && l.newsyslog.starts_with('/'),
                "service.toml: launchd folders must be absolute"
            );
        }
        Ok(settings)
    }
}

/// `kyubi service`.
#[derive(Debug, Parser)]
#[command(
    name = "kyubi service",
    about = "Kyubi under this platform's service manager"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Ask the current runtime: startup, liveness or readiness. Never reads retained status.
    Probe {
        /// The independent question to ask; requires installation probe settings.
        kind: kyubi_process::health::Kind,
    },
    /// Register the service: it starts with Windows and runs `kyubi run` with this configuration.
    Install {
        /// The channel configuration the service runs (an absolute path).
        #[arg(long)]
        config: PathBuf,
        /// The folder for Kyubi's own output (an absolute path).
        #[arg(long)]
        logs: PathBuf,
    },
    /// Stop the service and remove its registration. The data, settings and log folders stay.
    Uninstall,
    /// Show whether the service is registered and running.
    Status,
    /// Run as the service; the service manager starts this, people do not.
    Run {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        logs: PathBuf,
    },
}

/// Whether the command line asks for `kyubi service`.
pub fn requested(args: &[OsString]) -> bool {
    args.get(1).is_some_and(|word| word == "service")
}

/// Run `kyubi service …` with `manager`; `args` is the whole command line.
pub fn main(args: Vec<OsString>, manager: &dyn ServiceManager) -> ExitCode {
    let cli = match Cli::try_parse_from(args.into_iter().skip(1)) {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            return if error.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    match run(cli, manager) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            {
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr(), "kyubi service: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli, platform: &dyn ServiceManager) -> anyhow::Result<()> {
    let settings = Settings::shipped()?;
    match cli.command {
        Command::Probe { kind } => probe(kind),
        Command::Install { config, logs } => {
            let config = checked_file(&config, &settings)?;
            let logs = checked_folder(&logs, &settings)?;
            platform.install(&settings, &config, &logs)
        }
        Command::Uninstall => platform.uninstall(&settings),
        Command::Status => platform.status(&settings),
        Command::Run { config, logs } => {
            let config = checked_file(&config, &settings)?;
            let logs = checked_folder(&logs, &settings)?;
            platform.serve(settings, config, logs)
        }
    }
}

fn probe(kind: kyubi_process::health::Kind) -> anyhow::Result<()> {
    let settings = kyubi_process::health::Settings::configured()?
        .ok_or_else(|| anyhow::anyhow!("runtime probes are not configured"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let observed = runtime.block_on(kyubi_process::health::ask(&settings, kind))?;
    anyhow::ensure!(
        observed.passes(kind, &settings),
        "runtime probe {kind:?} refused: {:?}; owner progress {} ms ago; dependencies ready {}",
        observed.phase,
        observed.progress_age_ms,
        observed.dependencies_ready
    );
    println!("Runtime probe {kind:?}: {:?}", observed.phase);
    Ok(())
}

/// A path the host puts on a service command line: absolute, of bounded length, with no
/// quote or control character, so it is passed as one argument and never read as more.
fn checked_path(path: &Path, settings: &Settings) -> anyhow::Result<()> {
    let text = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("the path is not valid text: {}", path.display()))?;
    anyhow::ensure!(
        text.chars().count() <= settings.service.max_path_chars,
        "the path is longer than {} characters",
        settings.service.max_path_chars
    );
    anyhow::ensure!(
        !text.chars().any(|c| c == '"' || c.is_control()),
        "the path holds a quote or a control character: {text:?}"
    );
    anyhow::ensure!(path.is_absolute(), "the path must be absolute: {text}");
    anyhow::ensure!(
        !path
            .components()
            .any(|part| part == std::path::Component::ParentDir),
        "the path must not climb with `..`: {text}"
    );
    Ok(())
}

/// The configuration file: checked, and present.
fn checked_file(path: &Path, settings: &Settings) -> anyhow::Result<PathBuf> {
    checked_path(path, settings)?;
    anyhow::ensure!(
        path.is_file(),
        "the configuration file does not exist: {}",
        path.display()
    );
    Ok(path.to_owned())
}

/// The log folder: checked; it is created when the service first writes to it.
fn checked_folder(path: &Path, settings: &Settings) -> anyhow::Result<PathBuf> {
    checked_path(path, settings)?;
    anyhow::ensure!(
        !path.is_file(),
        "the log folder is a file: {}",
        path.display()
    );
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_settings_load() {
        let settings = Settings::shipped().unwrap();
        assert_eq!(settings.service.name, "kyubi");
        assert!(settings.logs.file_bytes >= SMALLEST_LOG_FILE);
    }

    #[test]
    fn settings_that_would_let_logs_grow_or_escape_are_refused() {
        let shipped = include_str!("../service.toml");
        for (from, to) in [
            ("file_bytes = 10485760", "file_bytes = 10"),
            ("files = 5", "files = 0"),
            ("file_name = \"kyubi.log\"", "file_name = \"../kyubi.log\""),
            ("stop_seconds = 60", "stop_seconds = 0"),
        ] {
            assert!(shipped.contains(from), "{from}");
            assert!(Settings::parse(&shipped.replace(from, to)).is_err(), "{to}");
        }
    }

    #[test]
    fn only_the_service_word_selects_the_service_host() {
        let line = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(requested(&line(&["kyubi", "service", "status"])));
        assert!(!requested(&line(&["kyubi", "run", "service"])));
        assert!(!requested(&line(&["kyubi"])));
    }

    #[test]
    fn hostile_paths_are_refused_before_any_service_call() {
        let settings = Settings::shipped().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("kyubi.toml");
        std::fs::write(&config, "[edge]\nid = \"x\"\n").unwrap();
        assert!(checked_file(&config, &settings).is_ok());
        let long = format!("/{}", "x".repeat(settings.service.max_path_chars + 1));
        for bad in [
            "kyubi.toml",
            "/etc/kyubi/\"kyubi.toml",
            "/etc/kyubi/kyubi.toml\" --other",
            "/etc/kyubi/kyu\nbi.toml",
            "/etc/kyubi/../shadow",
            long.as_str(),
            "/does/not/exist.toml",
        ] {
            assert!(checked_file(Path::new(bad), &settings).is_err(), "{bad:?}");
        }
        assert!(
            checked_folder(&config, &settings).is_err(),
            "a file is no folder"
        );
        assert!(checked_folder(directory.path(), &settings).is_ok());
    }

    #[test]
    fn under_systemd_the_command_points_to_systemctl() {
        let cli = Cli::try_parse_from(["kyubi service", "status"]).unwrap();
        let error = run(cli, &Systemd).unwrap_err().to_string();
        assert!(error.contains("systemctl"), "{error}");
    }
}
