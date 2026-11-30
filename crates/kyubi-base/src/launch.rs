//! `kyubi run`: the program's run command. It composes the roles' services around the engine:
//! waits for a source while the services serve, starts them, stops on a signal, and runs the
//! engine's pipeline with the ports the program passed in (refactor R1).
use crate::cli::RunArgs;
use crate::style;
use anyhow::Context as _;
use kyubi_collector::run::{NoSources, ReadServices, RunOptions, pipeline, prepare_setup};
use kyubi_core::EdgeId;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

impl From<&RunArgs> for RunOptions {
    fn from(args: &RunArgs) -> Self {
        Self {
            business_ingress: args.business_ingress.clone(),
            handover_timeout_ms: args.handover_timeout_ms,
            edge: args.edge.clone(),
        }
    }
}

/// Runs the command until Ctrl+C or SIGTERM, with the services the roles registered beside it.
pub(crate) fn run(
    config: &Path,
    args: &RunArgs,
    ports: &kyubi_collector::engine_ports::Ports,
    registry: &crate::role::Registry,
    build_packages: impl FnOnce(
        &Path,
        EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<ReadServices>,
) -> anyhow::Result<()> {
    // An installed program starts only as a whole install (its data folders beside it).
    kyubi_collector::deploy_folder::installed_whole()?;
    let kyubi_collector::engine_ports::Ports {
        credentials,
        owners,
        clock,
        logs,
    } = ports;
    let credentials = credentials.clone();
    let probe = kyubi_process::health::Settings::configured()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")?;
    let control_stop = CancellationToken::new();
    runtime.spawn(stop_on_signal(control_stop.clone()));
    let supervision = probe
        .map(|settings| runtime.block_on(kyubi_process::health::Supervisor::start(settings)))
        .transpose()?;
    // Only supervised operation parks a declared failure for diagnosis. Existing unsupervised
    // callers retain the original cancellation and nonzero-exit behavior.
    let stop = if supervision.is_some() {
        control_stop.child_token()
    } else {
        control_stop.clone()
    };
    let result = (|| -> anyhow::Result<()> {
        let options = RunOptions::from(args);
        let context = crate::role::Context {
            config: config.to_path_buf(),
            state: None,
            credentials: credentials.clone(),
            owners: owners.clone(),
            ports: registry.ports(),
            definitions: Arc::new(kyubi_collector::definitions_log::Writing::definitions(
                config,
            )),
            learning: Arc::new(kyubi_collector::learning_log::writing(config)),
        };
        let mut services = Vec::new();
        for (_role, service) in registry.services() {
            if let Some(prepared) = service.prepare(&context)? {
                services.push((service.name().to_owned(), prepared));
            }
        }
        let state = kyubi_collector::state::dir(config);
        crate::role::clear_health(&state);
        // Keep the existing startup warning when the program and installed adapters differ.
        for warning in crate::adapters::stale_bundled_warnings(config) {
            tracing::warn!("{warning}");
        }
        // In this process: no second program to start, and they stop with the run (joined below).
        let serving = std::cell::RefCell::new(Vec::new());
        let start_services = |services: Vec<(String, Box<dyn crate::role::Start>)>| {
            runtime.block_on(async {
                for (name, service) in services {
                    if let Some(task) =
                        crate::role::start(name, service, stop.clone(), state.clone()).await
                    {
                        serving.borrow_mut().push(task);
                    }
                }
            });
        };
        // The services end with the run: stopped, then joined, whichever way the run ends.
        let join_services = || {
            stop.cancel();
            let tasks = std::mem::take(&mut *serving.borrow_mut());
            runtime.block_on(async {
                for task in tasks {
                    let _ = task.await;
                }
            });
        };
        let mut waiting = Some(services);
        let mut setup = match prepare_setup(
            config,
            &options,
            credentials.clone(),
            owners,
            clock,
            logs,
            context.definitions.clone(),
        ) {
            Ok(setup) => setup,
            // Nothing to read yet, but a role serves (the web front door, for the first run and the
            // set-up form): serve it, and when the set-up gains a source go on into the full run in
            // this same process, the services still serving. No exit, so no restart to count.
            Err(e) if e.is::<NoSources>() && waiting.as_ref().is_some_and(|s| !s.is_empty()) => {
                if let Some(supervisor) = &supervision {
                    supervisor.watch().blocked();
                }
                // `say`, not `println!`: a full disk under the output must not stop the run.
                say("No sources yet: serving only the roles' services until one is set up.");
                start_services(waiting.take().unwrap_or_default());
                let every = Duration::from_millis(reload_interval(config).get());
                let store = kyubi_collector::state::store(config);
                let mut last =
                    kyubi_collector::run_reload::Snapshot::capture(config, &store, owners, logs)
                        .ok();
                let changed = || {
                    let now = kyubi_collector::run_reload::Snapshot::capture(
                        config, &store, owners, logs,
                    )
                    .ok();
                    let moved = now.is_some() && now != last;
                    if moved {
                        last = now;
                    }
                    moved
                };
                match until_sources(&stop, every, changed, || {
                    prepare_setup(
                        config,
                        &options,
                        credentials.clone(),
                        owners,
                        clock,
                        logs,
                        context.definitions.clone(),
                    )
                }) {
                    Some(setup) => {
                        say("A source is set up: starting collection.");
                        setup
                    }
                    None => {
                        join_services();
                        return Ok(());
                    }
                }
            }
            Err(e) => return Err(e),
        };
        if let Some(supervisor) = &supervision {
            supervisor.storage(setup.evidence_directory().to_owned())?;
            setup = setup.supervised(supervisor.watch());
        }
        let packages = match build_packages(config, setup.edge(), setup.settings()) {
            Ok(packages) => packages,
            Err(e) => {
                join_services();
                return Err(e);
            }
        };
        let status_every = Duration::from_millis(setup.settings().runtime.status_interval_ms.get());
        if let Some(services) = waiting.take() {
            start_services(services);
        }
        if let Some(supervisor) = &supervision {
            supervisor.watch().recovering();
        }
        let ran = runtime.block_on(async {
            let report: kyubi_collector::engine_ports::Reporter = Arc::new(style::Terminal);
            pipeline(setup, stop.clone(), status_every, report, packages)
                .await
                .map(drop)
        });
        join_services();
        ran
    })();
    if let (Err(error), Some(supervisor)) = (&result, &supervision)
        && !control_stop.is_cancelled()
    {
        supervisor.watch().blocked();
        tracing::error!(
            "Collection is blocked; restore its storage/configuration before restarting: {error:#}"
        );
        runtime.block_on(control_stop.cancelled());
    }
    control_stop.cancel();
    let closed = supervision.map(|supervisor| runtime.block_on(supervisor.close()));
    // A check still on the blocking pool (a held output's credential store that does not
    // answer) never holds the exit longer than the settings' shutdown slack.
    runtime.shutdown_timeout(shutdown_slack(config));
    closed.transpose()?;
    result
}

/// How long closing waits for work still on the blocking pool: the publishing shutdown slack.
fn shutdown_slack(config: &Path) -> Duration {
    Duration::from_millis(
        kyubi_collector::settings::existing(config)
            .ok()
            .flatten()
            .map_or_else(
                || kyubi_collector::settings::bootstrap().publishing,
                |s| s.policy.publishing,
            )
            .shutdown_slack_ms
            .get(),
    )
}

/// How often the set-up is looked at for a change: the collector's own reload interval.
fn reload_interval(config: &Path) -> std::num::NonZeroU64 {
    kyubi_collector::settings::existing(config)
        .ok()
        .flatten()
        .map_or_else(
            || kyubi_collector::settings::bootstrap().runtime,
            |s| s.policy.runtime,
        )
        .reload_interval_ms
}

/// Wait until the set-up has a source, looking every `every` and preparing only when `changed`
/// says the set-up moved: the prepared run, or none when the run is stopped first. A set-up that
/// is still being edited (another refusal) is said once and waited on, never ended on.
fn until_sources<T>(
    stop: &CancellationToken,
    every: Duration,
    mut changed: impl FnMut() -> bool,
    mut prepare: impl FnMut() -> anyhow::Result<T>,
) -> Option<T> {
    // Slices short enough that Ctrl+C or a service stop is answered at once.
    const SLICE: Duration = Duration::from_millis(100);
    let mut said = None;
    loop {
        let until = std::time::Instant::now() + every;
        loop {
            if stop.is_cancelled() {
                return None;
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(SLICE));
        }
        if !changed() {
            continue;
        }
        match prepare() {
            Ok(setup) => return Some(setup),
            Err(e) if e.is::<NoSources>() => {}
            Err(e) => {
                let cause = format!("{e:#}");
                if said.as_ref() != Some(&cause) {
                    tracing::warn!("The set-up is not ready yet: {cause}");
                    said = Some(cause);
                }
            }
        }
    }
}

/// Cancels `stop` on Ctrl+C or SIGTERM.
pub async fn stop_on_signal(stop: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut term) = signal(SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            stop.cancel();
            return;
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
    stop.cancel();
}

/// One line for the person running Kyubi, on standard output; a stream that refuses it (a full
/// disk, a closed pipe) is not an error of the run.
fn say(line: &str) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stdout(), "{line}");
}

#[cfg(test)]
mod hand_over_tests {
    use super::*;
    use anyhow::anyhow;
    use std::cell::Cell;
    use std::path::PathBuf;

    #[test]
    fn a_source_set_up_while_serving_continues_in_this_run() {
        let stop = CancellationToken::new();
        let looked = Cell::new(0);
        let prepared = Cell::new(0);
        // The set-up changes on the third look and has a source on the second preparation.
        let setup = until_sources(
            &stop,
            Duration::from_millis(1),
            || {
                looked.set(looked.get() + 1);
                looked.get() >= 3
            },
            || {
                prepared.set(prepared.get() + 1);
                if prepared.get() < 2 {
                    Err(NoSources(PathBuf::from("kyubi.toml")).into())
                } else {
                    Ok("full run")
                }
            },
        );
        assert_eq!(setup, Some("full run"));
        // Prepared only when the set-up moved; the run was never stopped (no exit, no restart).
        assert_eq!(prepared.get(), 2);
        assert!(!stop.is_cancelled());
    }

    #[test]
    fn a_set_up_still_being_edited_is_waited_on_not_ended_on() {
        let stop = CancellationToken::new();
        let prepared = Cell::new(0);
        let setup = until_sources(
            &stop,
            Duration::from_millis(1),
            || true,
            || {
                prepared.set(prepared.get() + 1);
                match prepared.get() {
                    1 => Err(anyhow!("half-written settings")),
                    2 => Err(NoSources(PathBuf::from("kyubi.toml")).into()),
                    _ => Ok(()),
                }
            },
        );
        assert_eq!(setup, Some(()));
    }

    #[test]
    fn a_stop_while_serving_ends_without_preparing() {
        let stop = CancellationToken::new();
        stop.cancel();
        let setup: Option<()> = until_sources(
            &stop,
            Duration::from_secs(3600),
            || panic!("looked after the stop"),
            || panic!("prepared after the stop"),
        );
        assert_eq!(setup, None);
    }

    #[test]
    fn the_change_signal_works_on_a_box_with_no_source() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("kyubi.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-a\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let store = kyubi_collector::state::store(&config);
        let before = kyubi_collector::run_reload::Snapshot::capture(
            &config,
            &store,
            &Default::default(),
            &kyubi_collector::engine_ports::disk(),
        )
        .unwrap();
        assert!(
            before
                == kyubi_collector::run_reload::Snapshot::capture(
                    &config,
                    &store,
                    &Default::default(),
                    &kyubi_collector::engine_ports::disk()
                )
                .unwrap()
        );
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"box-b\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        assert!(
            before
                != kyubi_collector::run_reload::Snapshot::capture(
                    &config,
                    &store,
                    &Default::default(),
                    &kyubi_collector::engine_ports::disk()
                )
                .unwrap()
        );
    }
}
