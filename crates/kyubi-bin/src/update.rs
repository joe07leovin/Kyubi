//! `kyubi update`: Kyubi updates itself from a signed release (tasks/lanes/self-update.md).
//! A release is checked (kyubi-security::release), staged beside the running version, switched
//! to on trial, and kept only once its own probe answers healthy in time; otherwise Kyubi
//! switches back by itself and raises one alarm. Only the program folder is ever written: the
//! data folder is not touched.

mod fetch;
mod health;
mod places;
mod settings;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use kyubi_security::release::{self, Version};

use health::Probe;
use places::{Places, Slot, State};
use settings::{Form, Settings};

/// The version of this program, as a release names it.
pub fn running_version() -> anyhow::Result<Version> {
    Version::parse(env!("CARGO_PKG_VERSION")).map_err(anyhow::Error::new)
}

#[derive(Debug, Parser)]
#[command(
    name = "kyubi update",
    about = "Kyubi updates itself from a signed release"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Say whether the update source holds a newer signed release. Changes nothing.
    Check,
    /// Update now: from the update source, or from a release folder (`--file`, for a site
    /// without a network). The new version is kept only once it answers healthy.
    Apply {
        /// A release folder (release.json, release.sig and the program).
        #[arg(long)]
        file: Option<PathBuf>,
        /// Install an older release than the running one.
        #[arg(long)]
        allow_downgrade: bool,
        /// The configuration the service runs, for the health probe (an absolute path).
        #[arg(long)]
        config: PathBuf,
    },
    /// The scheduled update: as `apply` from the update source, only inside the settings'
    /// window; outside it, does nothing. A timer runs this.
    Scheduled {
        #[arg(long)]
        config: PathBuf,
    },
    /// Go back to the previous version now.
    Rollback,
    /// Show the active and previous versions, a version on trial, and an alarm not yet seen.
    Status,
    /// Start the active version with the given arguments (the service manager runs this): a
    /// version on trial starts once; started again before it was proven healthy, the previous
    /// version starts instead and one alarm is raised.
    Launch {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
}

/// Whether the command line asks for `kyubi update`.
pub fn requested(args: &[OsString]) -> bool {
    args.get(1).is_some_and(|word| word == "update")
}

/// Run `kyubi update …`; `args` is the whole command line.
pub fn main(args: Vec<OsString>) -> ExitCode {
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
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("kyubi update: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn now_ms() -> i64 {
    kyubi_base::log_view::now().get()
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let places = Places::of_running_program()?;
    let settings = Settings::load(&places.root)?;
    match cli.command {
        Command::Launch { args } => launch(&places, &args),
        Command::Status => {
            let mut state = places.load()?;
            println!("{}", describe(&state));
            if let Some(alarm) = state.alarm.take() {
                println!(
                    "Alarm: the update to {} was rolled back: {}",
                    alarm.version, alarm.reason
                );
                places.save(&state)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Rollback => {
            let state = places.load()?;
            anyhow::ensure!(
                state.previous.is_some(),
                "there is no previous version to go back to"
            );
            places.save(&places::rolled_back(
                &state,
                "rolled back by hand",
                now_ms(),
            ))?;
            restart(&settings)?;
            println!("Back to {}.", slot_name(places.load()?.active));
            Ok(ExitCode::SUCCESS)
        }
        Command::Check => {
            let source = fetch::source_of(&settings)?;
            let folder = fetch::fetch(&source, &places, &settings)?;
            let checked = release::check(
                &folder,
                &trust(&settings)?,
                &release::this_platform(),
                running_version()?,
                true,
            )
            .map_err(anyhow::Error::new)?;
            let found = checked.manifest.version;
            if found > running_version()? {
                match settings.form {
                    Form::Container => println!(
                        "A new image is available: Kyubi {found}. Pull it; Kubernetes and Helm roll themselves."
                    ),
                    Form::Service => println!(
                        "Kyubi {found} is available (this is {}). `kyubi update apply` installs it.",
                        running_version()?
                    ),
                }
            } else {
                println!("Kyubi {} is the newest signed release.", running_version()?);
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Apply {
            file,
            allow_downgrade,
            config,
        } => {
            refuse_container(&settings)?;
            let folder = match file {
                Some(file) => file,
                None => fetch::fetch(&fetch::source_of(&settings)?, &places, &settings)?,
            };
            update(&places, &settings, &folder, allow_downgrade, &config)
        }
        Command::Scheduled { config } => {
            refuse_container(&settings)?;
            if !settings.in_window(now_ms()) {
                println!("Outside the update window: nothing done.");
                return Ok(ExitCode::SUCCESS);
            }
            let folder = fetch::fetch(&fetch::source_of(&settings)?, &places, &settings)?;
            update(&places, &settings, &folder, false, &config)
        }
    }
}

fn refuse_container(settings: &Settings) -> anyhow::Result<()> {
    anyhow::ensure!(
        settings.form == Form::Service,
        "this Kyubi runs in a container: it reports new images (`kyubi update check`); the image is pulled and rolled by whatever runs it"
    );
    Ok(())
}

fn trust(settings: &Settings) -> anyhow::Result<release::Trust> {
    release::Trust::new(
        &settings.keys,
        settings.manifest_bytes,
        settings.program_bytes,
    )
    .map_err(anyhow::Error::new)
}

fn update(
    places: &Places,
    settings: &Settings,
    folder: &Path,
    allow_downgrade: bool,
    config: &Path,
) -> anyhow::Result<ExitCode> {
    let steps = Steps {
        places,
        settings,
        restart: &|| restart(settings),
        probe: &|program: &Path| -> Box<dyn Probe> {
            Box::new(health::StatusProbe {
                program: program.to_owned(),
                args: settings.probe.clone(),
                config: config.to_owned(),
                timeout: Duration::from_secs(settings.probe_every_seconds),
            })
        },
        now: &now_ms,
        sleep: &std::thread::sleep,
    };
    match apply(&steps, folder, running_version()?, allow_downgrade)? {
        Outcome::Updated(v) => {
            println!("Updated to {v}: it answered healthy and stays.");
            Ok(ExitCode::SUCCESS)
        }
        Outcome::RolledBack { version, reason } => {
            eprintln!(
                "Alarm: {version} was not healthy ({reason}); switched back to {}.",
                slot_name(places.load()?.active)
            );
            Ok(ExitCode::FAILURE)
        }
    }
}

/// Restart the service through the platform's own manager, so it starts the active version.
fn restart(settings: &Settings) -> anyhow::Result<()> {
    let command = settings.restart_command();
    let (program, args) = command
        .split_first()
        .context("no restart command for this platform in update.toml")?;
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("cannot run {program}"))?;
    anyhow::ensure!(status.success(), "{program} ended with {status}");
    Ok(())
}

/// What an update needs from outside, so the tests can stand in for the service manager.
pub struct Steps<'a> {
    pub places: &'a Places,
    pub settings: &'a Settings,
    pub restart: &'a dyn Fn() -> anyhow::Result<()>,
    pub probe: &'a dyn Fn(&Path) -> Box<dyn Probe>,
    pub now: &'a dyn Fn() -> i64,
    pub sleep: &'a dyn Fn(Duration),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Updated(Version),
    RolledBack { version: Version, reason: String },
}

/// Check, stage, switch on trial, restart, and keep the new version only if it answers
/// healthy in time; otherwise switch back, restart, and keep one alarm. A refused release
/// changes nothing.
pub fn apply(
    steps: &Steps<'_>,
    folder: &Path,
    running: Version,
    allow_downgrade: bool,
) -> anyhow::Result<Outcome> {
    let s = steps.settings;
    let checked = release::check(
        folder,
        &trust(s)?,
        &release::this_platform(),
        running,
        allow_downgrade,
    )
    .map_err(anyhow::Error::new)?;
    let version = checked.manifest.version;
    steps.places.clear_leftovers()?;
    steps.places.stage(&checked, s.program_bytes)?;
    let state = steps.places.load()?;
    let before = (steps.probe)(&steps.places.program_of(state.active)).instance();
    let switched_at = (steps.now)();
    let deadline = switched_at + i64::try_from(s.health_seconds * 1000).unwrap_or(i64::MAX);
    steps
        .places
        .save(&places::switched(&state, version, deadline))?;
    (steps.restart)()?;
    let probe = (steps.probe)(&steps.places.program_of(Slot::Version(version)));
    let healthy = health::wait_healthy(
        probe.as_ref(),
        switched_at,
        before,
        deadline,
        Duration::from_secs(s.probe_every_seconds),
        steps.now,
        steps.sleep,
    );
    let now = steps.places.load()?;
    match healthy {
        // Only a trial still in place is confirmed: a launcher that rolled it back has the say.
        Ok(()) if now.trial.is_some_and(|t| t.version == version) => {
            let kept = places::confirmed(&now);
            steps.places.save(&kept)?;
            steps.places.prune(&kept, s.keep_versions)?;
            Ok(Outcome::Updated(version))
        }
        Ok(()) => Ok(Outcome::RolledBack {
            version,
            reason: now.alarm.map_or_else(
                || "it was switched back while on trial".into(),
                |a| a.reason,
            ),
        }),
        Err(reason) => {
            if now.active == Slot::Version(version) {
                steps
                    .places
                    .save(&places::rolled_back(&now, &reason, (steps.now)()))?;
                (steps.restart)()?;
            }
            Ok(Outcome::RolledBack { version, reason })
        }
    }
}

/// The program a start runs now, with the choice saved first, and an alarm raised by this
/// choice (said once, by whoever starts it). The Windows service host and `launch` both use it.
pub fn program_to_start(places: &Places) -> anyhow::Result<(PathBuf, Option<String>)> {
    let state = places.load()?;
    let (slot, next) = places::at_start(places, &state, now_ms());
    if next != state {
        places.save(&next)?;
    }
    let alarm = next
        .alarm
        .as_ref()
        .filter(|a| state.alarm.as_ref() != Some(*a))
        .map(|a| format!("the update to {} was rolled back: {}", a.version, a.reason));
    Ok((places.program_of(slot), alarm))
}

/// The program folder of the running program, for the service host.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn places() -> anyhow::Result<Places> {
    Places::of_running_program()
}

/// Start the active version (see `Launch`): the choice is saved before the program starts.
fn launch(places: &Places, args: &[OsString]) -> anyhow::Result<ExitCode> {
    let (program, alarm) = program_to_start(places)?;
    if let Some(alarm) = alarm {
        eprintln!("kyubi update: alarm: {alarm}");
    }
    let mut command = std::process::Command::new(&program);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // The service manager keeps watching the same process: it becomes the program.
        let error = command.exec();
        Err(anyhow::Error::new(error).context(format!("cannot start {}", program.display())))
    }
    #[cfg(not(unix))]
    {
        let status = command
            .status()
            .with_context(|| format!("cannot start {}", program.display()))?;
        Ok(ExitCode::from(
            u8::try_from(status.code().unwrap_or(1)).unwrap_or(1),
        ))
    }
}

fn slot_name(slot: Slot) -> String {
    match slot {
        Slot::Installed => "the installed version".to_owned(),
        Slot::Version(v) => v.to_string(),
    }
}

fn describe(state: &State) -> String {
    let mut text = format!("Active: {}", slot_name(state.active));
    if let Some(previous) = state.previous {
        text.push_str(&format!("\nPrevious: {}", slot_name(previous)));
    }
    if let Some(trial) = state.trial {
        text.push_str(&format!(
            "\nOn trial: {} (not yet proven healthy)",
            trial.version
        ));
    }
    text
}

#[cfg(test)]
mod tests;
