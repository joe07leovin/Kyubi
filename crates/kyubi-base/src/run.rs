//! `kyubi run`: the pipeline (M4, basic).
//!
//! One installed source per connection feeds its events, through a bounded channel, into one task that
//! batches them (`Batcher`) and seals each batch in the raw log (one sync per batch) before
//! anything else sees them. Nothing here writes to a PLC. Alarms from every adapter go through one
//! hand-off (`run_alarms`) to the log output.
//!
//! Shutdown (Ctrl+C or SIGTERM): the sources are told to stop, hand over everything they received
//! and record a closing gap per channel; the batcher flushes; the log is closed; exit status 0.

use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use futures_core::Stream as _;
use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, ChannelId, DataGap, EdgeId, GapCause, LogId,
    LogReplay as _, LogStore as _, Record, SeqId, Source, SourceChannel, SourceEvent, TimestampMs,
};
use kyubi_wal::{BatchPolicy, Batcher, LogMode, Sealing, WalConfig, WalWriter};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::cli::RunArgs;
use crate::log_view::{Names, time_text};
use crate::run_alarms::{self, AlarmCounts};
use crate::run_backfill::{self, BackfillOutput, DeviceBackfill, Recent};
use crate::style::{self, Stream, Tone};

/// Runs the command until Ctrl+C or SIGTERM, with the services the roles registered beside it.
pub(crate) fn run(
    config: &Path,
    args: &RunArgs,
    ports: &crate::engine_ports::Ports,
    registry: &crate::role::Registry,
    build_packages: impl FnOnce(
        &Path,
        EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<ReadServices>,
) -> anyhow::Result<()> {
    let crate::engine_ports::Ports {
        credentials,
        owners,
        clock,
        storage,
    } = ports;
    let credentials = credentials.clone();
    let context = crate::role::Context {
        config: config.to_path_buf(),
        state: None,
        credentials: credentials.clone(),
        owners: owners.clone(),
    };
    let mut services = Vec::new();
    for (_role, service) in registry.services() {
        if let Some(prepared) = service.prepare(&context)? {
            services.push((service.name().to_owned(), prepared));
        }
    }
    let state = crate::state::dir(config);
    crate::role::clear_health(&state);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")?;
    let stop = CancellationToken::new();
    runtime.spawn(stop_on_signal(stop.clone()));
    // In this process: no second program to start, and they stop with the run.
    let start_services = |services: Vec<(String, Box<dyn crate::role::Start>)>| {
        runtime.block_on(async {
            for (name, service) in services {
                crate::role::start(name, service, stop.clone(), state.clone()).await;
            }
        });
    };
    let mut waiting = Some(services);
    let setup = match prepare_setup(config, args, credentials.clone(), owners, clock, storage) {
        Ok(setup) => setup,
        // Nothing to read yet, but a role serves (the web front door, for the first run and the
        // set-up form): serve it, and when the set-up gains a source go on into the full run in
        // this same process, the services still serving. No exit, so no restart to count.
        Err(e) if e.is::<NoSources>() && waiting.as_ref().is_some_and(|s| !s.is_empty()) => {
            println!("No sources yet: serving only the roles' services until one is set up.");
            start_services(waiting.take().unwrap_or_default());
            let every = Duration::from_millis(reload_interval(config).get());
            let store = crate::state::store(config);
            let mut last =
                crate::run_reload::Snapshot::capture(config, &store, owners, storage).ok();
            let changed = || {
                let now =
                    crate::run_reload::Snapshot::capture(config, &store, owners, storage).ok();
                let moved = now.is_some() && now != last;
                if moved {
                    last = now;
                }
                moved
            };
            match until_sources(&stop, every, changed, || {
                prepare_setup(config, args, credentials.clone(), owners, clock, storage)
            }) {
                Some(setup) => {
                    println!("A source is set up: starting collection.");
                    setup
                }
                None => return Ok(()),
            }
        }
        Err(e) => return Err(e),
    };
    let packages = build_packages(config, setup.edge.clone(), setup.settings)?;
    let status_every = Duration::from_millis(setup.settings.runtime.status_interval_ms.get());
    if let Some(services) = waiting.take() {
        start_services(services);
    }
    runtime.block_on(async {
        let mut out = std::io::stdout();
        pipeline(setup, stop, status_every, &mut out, packages)
            .await
            .map(drop)
    })
}

/// How often the set-up is looked at for a change: the collector's own reload interval.
fn reload_interval(config: &Path) -> std::num::NonZeroU64 {
    crate::settings::existing(config)
        .ok()
        .flatten()
        .map_or_else(
            || crate::settings::bootstrap().runtime,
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
                    eprintln!("The set-up is not ready yet: {cause}");
                    said = Some(cause);
                }
            }
        }
    }
}

/// Nothing is selected to read yet.
#[derive(Debug)]
pub(crate) struct NoSources(PathBuf);

impl std::fmt::Display for NoSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no selected sources to read: configure an installed source with connections template/apply, or select data in the existing workspace at {}",
            self.0.display()
        )
    }
}

impl std::error::Error for NoSources {}

/// Pin one revision while resolving sources, names and both Kokonoe projections.
pub(crate) fn prepare_setup(
    config: &Path,
    args: &RunArgs,
    credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    owners: &kyubi_core::KindOwners,
    clock: &crate::engine_ports::Clock,
    storage: &crate::engine_ports::LogStorage,
) -> anyhow::Result<Setup> {
    let store = crate::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _revision_lock = crate::mapping_export::lock_destination(&store)?;
    crate::mapping_commit::reconcile(&store, &mut std::io::stderr())?;
    let channels = crate::workspace::load(config)?;
    let settings = crate::settings::load(config)?.policy;
    anyhow::ensure!(
        channels
            .installed
            .connections
            .iter()
            .filter(|s| s.enabled && !s.channels.is_empty())
            .count()
            <= settings.runtime.max_source_workers.get(),
        "configured sources exceed the runtime worker budget"
    );
    if channels
        .installed
        .connections
        .iter()
        .all(|s| !s.enabled || s.channels.is_empty())
        && channels.mapping_catalog.is_none()
        && args.business_ingress.is_none()
        && !channels.installed.connections.iter().any(|s| {
            s.enabled
                && s.resource == kyubi_adapter_contract::adapter::ResourceKind::Names
                && s.settings
                    .values
                    .get("directory")
                    .is_some_and(|s| !s.is_empty())
        })
    {
        return Err(NoSources(config.to_path_buf()).into());
    }
    let edge = channels.edge_id(args.edge.as_deref())?;
    let names = Names::from_channels(config, &channels);
    let configured = crate::workspace::sources(&channels);
    let mut reload = crate::run_reload::Watch::new(
        config,
        edge.clone(),
        configured,
        credentials.clone(),
        owners.clone(),
        clock.clone(),
        storage.clone(),
    )?;
    reload.readiness_timeout = Duration::from_millis(
        args.handover_timeout_ms
            .map(u64::from)
            .unwrap_or(settings.runtime.handover_timeout_ms.get()),
    );
    reload.observe_publication();
    let kokonoe = match &channels.kokonoe {
        None => None,
        Some(kokonoe) => {
            let configured = crate::workspace::sources(&channels);
            Some(
                crate::run_kokonoe::Pinned::capture(
                    kokonoe,
                    &channels,
                    &configured,
                    &edge,
                    config,
                    owners,
                )?
                .with_credentials(credentials.clone())?
                .with_policy(settings.publishing)
                .observed(reload.metrics.clone())
                .build()
                .context("Kyubi Host could not be set up")?,
            )
        }
    };
    let business = args
        .business_ingress
        .as_deref()
        .map(|path| {
            let captured = crate::workspace::restart_component_settings(config)?;
            let draft = captured
                .get(kyubi_ingest_json::server_settings::OWNER_ID)
                .context("Native ingress settings owner is unavailable")?;
            let ingress =
                kyubi_ingest_json::server_settings::JsonIngressSettings::from_draft(draft)
                    .map_err(anyhow::Error::msg)?;
            crate::run_business::Profile::read(path, &settings, ingress, credentials.clone())
        })
        .transpose()?;
    settings
        .fault_controls
        .validate_sources(&channels.installed)
        .map_err(anyhow::Error::msg)?;
    let installed = kyubi_config::installed_sources::resolve_all(
        &crate::state::dir(config),
        &channels.installed,
        settings.packages,
        settings.packages.executable_bytes,
    )
    .map_err(anyhow::Error::msg)?;
    kyubi_integration::sources::validate(
        &channels.installed,
        &installed
            .iter()
            .map(|l| l.package.clone())
            .collect::<Vec<_>>(),
        settings.admission,
    )
    .map_err(anyhow::Error::msg)?;
    let setup = Setup {
        owners: owners.clone(),
        clock: clock.clone(),
        storage: storage.clone(),
        settings,
        business,
        state_dir: crate::state::dir(config),
        log_dir: channels.log_dir(),
        edge,
        site: channels.site.clone(),
        installed: channels
            .installed
            .definitions(settings.security)
            .map_err(anyhow::Error::msg)?,
        installed_channels: channels.installed_channels,
        names,
        dedupe_skew: if channels.dedupe_override {
            channels.dedupe_skew
        } else {
            Duration::from_millis(settings.collector.default_dedupe_skew_ms)
        },
        kokonoe,
        reload,
    };
    Ok(setup)
}

/// What `run` needs, read from the configuration.
pub(crate) struct Setup {
    settings: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    business: Option<crate::run_business::Profile>,
    reload: crate::run_reload::Watch,
    state_dir: PathBuf,
    log_dir: PathBuf,
    edge: EdgeId,
    site: Option<EdgeId>,
    installed: Vec<kyubi_adapter_contract::adapter_capabilities::SourceDefinition>,
    installed_channels: Vec<SourceChannel>,
    names: Names,
    /// `[backfill] dedupe_skew_ms`.
    dedupe_skew: std::time::Duration,
    /// `[kokonoe]`'s faces, when Kokonoe is enabled (ADR 0018).
    kokonoe: Option<crate::run_kokonoe::Prepared>,
    /// The owners of record kinds the core does not open, from the program.
    owners: kyubi_core::KindOwners,
    /// The wall clock, from the program.
    clock: crate::engine_ports::Clock,
    /// Where the logs are stored, from the program.
    storage: crate::engine_ports::LogStorage,
}

/// What a finished run counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Totals {
    values: u64,
    gaps: u64,
    alarms: u64,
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

/// What the sealing task and the status line share.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    policy: std::sync::OnceLock<kyubi_adapter_contract::configuration::RuntimePolicy>,
    collector: kyubi_adapter_contract::configuration::CollectorPolicy,
    pub last_append_us: AtomicU64,
    pub append_count: AtomicU64,
    pub append_failures: AtomicU64,
    pub payload_bytes: AtomicU64,
    pub values: AtomicU64,
    pub gaps: AtomicU64,
    /// The slowest `append` so far, in milliseconds.
    pub worst_append_ms: AtomicU64,
    pub worst_append_us: AtomicU64,
}
impl Counters {
    fn with_settings(
        settings: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Self {
        Self {
            policy: std::sync::OnceLock::from(settings.runtime),
            collector: settings.collector,
            ..Self::default()
        }
    }
    pub(crate) fn runtime_policy(&self) -> &kyubi_adapter_contract::configuration::RuntimePolicy {
        self.policy
            .get_or_init(|| crate::settings::bootstrap().runtime)
    }
}

/// Statistics remain reportable independently of slow device teardown.
struct RunStats {
    counters: Arc<Counters>,
}

impl RunStats {
    fn report(&self, phase: &'static str) {
        tracing::info!(
            phase,
            worst_append_ms = self.counters.worst_append_ms.load(Ordering::Relaxed),
            "run statistics"
        );
    }
}

impl Drop for RunStats {
    fn drop(&mut self) {
        self.report("run statistics scope ended");
    }
}

#[cfg(test)]
use crate::run_sources::failure as feeder_failure;
use crate::run_sources::{DeviceState, FeedOutcome};
#[cfg(test)]
use kyubi_core::{DeviceId, RunId};
/// Opens the log, starts the sources and runs until `stop` is cancelled and everything is sealed.
async fn pipeline(
    mut setup: Setup,
    stop: CancellationToken,
    status_every: Duration,
    out: &mut dyn std::io::Write,
    packages: ReadServices,
) -> anyhow::Result<Totals> {
    let runtime_policy = setup.settings.runtime;
    let (alarm_sink, alarm_counts, finish_alarms, alarm_task) =
        run_alarms::start_with_policy(setup.clock.clone(), runtime_policy);
    let sink: Arc<dyn AlarmSink> = alarm_sink;

    std::fs::create_dir_all(&setup.log_dir)
        .with_context(|| format!("cannot create the log folder {}", setup.log_dir.display()))?;
    let raw_log = LogId::raw(setup.edge.clone());
    let config = WalConfig::builder(
        &setup.log_dir,
        raw_log.clone(),
        LogMode::Sealing,
        sink.clone(),
    )
    .site(setup.site.clone())
    .policy(setup.settings.storage)
    .owners(setup.owners.clone())
    .storage(setup.storage.clone())
    .clock(crate::engine_ports::log_clock(&setup.clock))
    .max_batch_bytes(if setup.business.is_some() {
        runtime_policy.business_batch_bytes.get()
    } else {
        runtime_policy.telemetry_batch_bytes.get()
    })
    .build()
    .map_err(|e| anyhow!("{e}"))?;
    let policy = BatchPolicy::from(&config);
    let wal = WalWriter::<Sealing>::open(config)
        .await
        .with_context(|| format!("cannot open the log at {}", setup.log_dir.display()))?;

    let (business_port, business_requests) =
        crate::run_business::channel_with_capacity(stop.clone(), runtime_policy.business_queue);
    let business_capacity = setup.business.as_ref().map_or(
        runtime_policy.business_index_capacity.get(),
        crate::run_business::Profile::capacity,
    );
    let business_index = if setup.business.is_some() {
        crate::run_business::rebuild(&wal, business_capacity).await?
    } else {
        kyubi_business::business::DurableIndex::new(0)
    };
    let business_listener = match setup.business.take() {
        Some(profile) => Some(profile.bind_with_limits(setup.settings.ingress).await?),
        None => None,
    };
    let configured = setup.installed_channels.clone();
    let wanted: HashSet<ChannelId> = configured.iter().map(SourceChannel::id).collect();
    let earlier = tokio::select! {biased;()=stop.cancelled()=>HashMap::new(),result=last_times_since(&wal,&wanted,None,setup.settings.collector)=>result?};

    let head = wal.head();
    let filesystem = kyubi_wal::fs_kind::probe(&setup.log_dir).unwrap_or_else(|_| "unknown".into());
    for line in summary(
        &setup,
        &configured,
        &filesystem,
        head.map(|h| h.id().get()),
        earlier.len(),
    ) {
        writeln!(out, "{line}")?;
    }
    out.flush()?;

    let counters = Arc::new(Counters::with_settings(&setup.settings));
    let stats = Arc::new(RunStats {
        counters: counters.clone(),
    });
    let (to_log, from_sources) = mpsc::channel::<Record>(runtime_policy.live_queue.get());
    let business_task = business_listener.map(|(listener, policy)| {
        let guard = to_log.clone();
        let stop = stop.clone();
        tokio::spawn(async move {
            let _guard = guard;
            let result =
                kyubi_ingest_json::server::serve(listener, policy, business_port, stop.clone())
                    .await;
            if result.is_err() {
                stop.cancel();
            }
            result
        })
    });
    let (to_backfill, from_backfill) =
        mpsc::channel::<BackfillOutput>(runtime_policy.backfill_queue.get());
    let recent = Arc::new(Recent::with_policy(setup.settings.recovery));
    let runtime_reader = wal.reader();
    // The writer already verified this log. Its lock-free reader publishes only
    // synced batches and the growing sparse index. A detached reopen would verify
    // everything again and leave delivery rescanning each new segment per batch.
    let kokonoe = setup.kokonoe.map(|prepared| {
        crate::run_kokonoe::KokonoeTasks::from_writer(prepared.alarmed(&sink), &wal)
    });
    let (runtime_audit, runtime_requests) = mpsc::channel(runtime_policy.audit_queue.get());
    let writer = tokio::spawn(seal(
        wal,
        policy,
        SealInputs {
            from_sources,
            from_backfill,
            runtime_requests,
            business_requests,
            business_index,
            clock: setup.clock.clone(),
        },
        recent.clone(),
        counters.clone(),
        stop.clone(),
    ));

    let factory = SourceFactory {
        browse: packages.browse,
        packages: packages.source,
        history: packages.history,
        edge: setup.edge.clone(),
        reader: runtime_reader.clone(),
        recent: recent.clone(),
        raw: to_log.downgrade(),
        source_batches: runtime_audit.downgrade(),
        backfill: to_backfill.downgrade(),
        sink: sink.clone(),
        stats: stats.clone(),
        dedupe_skew: setup.dedupe_skew,
        planning: setup.settings.planning,
        clock: setup.clock.clone(),
    };
    let (source_control, source_supervisor) =
        crate::run_sources::channel(stop.clone(), setup.settings, setup.clock.clone())?;
    let states = source_control.states.clone();
    let mut operations = crate::operations::Monitor::start(
        setup.state_dir.clone(),
        runtime_reader.clone(),
        counters.clone(),
        states.clone(),
        setup.reload.metrics.clone(),
    );
    let initial = factory.build_packages(
        std::mem::take(&mut setup.installed),
        setup.reload.snapshot.digest,
    )?;
    let sources = tokio::spawn(source_supervisor.run(
        initial,
        runtime_audit.clone(),
        to_log,
        to_backfill,
        runtime_reader.clone(),
    ));
    let finish_reload = CancellationToken::new();
    let reload = Some(tokio::spawn(crate::run_reload::serve(
        setup.reload,
        kokonoe,
        crate::run_reload::Services {
            reader: runtime_reader,
            sender: runtime_audit,
            stop: stop.clone(),
            finish: finish_reload.clone(),
            sources: source_control,
            factory,
        },
    )));
    let status = tokio::spawn(status_lines(
        status_every,
        counters.clone(),
        alarm_counts.clone(),
        states,
        stats.clone(),
        stop.clone(),
        setup.clock.clone(),
    ));

    // Degraded policy (C02): a device that fails terminally stops, but the
    // others keep collecting; its failure is recorded and surfaced as a
    // non-zero exit once the run ends. Requested shutdown (Ctrl+C/SIGTERM) ends
    // every feeder cleanly, so nothing is recorded here and the exit stays 0.
    let source_result = sources
        .await
        .map_err(|e| anyhow!("source supervisor failed: {e}"));
    if !source_result.as_ref().is_ok_and(|result| result.is_ok()) {
        stop.cancel();
    }
    let device_failures = source_result.and_then(|result| result);
    if let Some(task) = business_task {
        stop.cancel();
        task.await
            .map_err(|e| anyhow!("business ingress task failed: {e}"))??;
    }

    // Sources are done: nothing more will arrive. The writer flushes and ends.
    let sealed = writer
        .await
        .map_err(|e| anyhow!("the log task failed: {e}"));
    stop.cancel();
    let _ = status.await;
    // The final checkpoint runs while the alarm task is still draining, so a
    // DurabilityLost alarm raised by a failed ACKED write is not lost. Keep its
    // outcome and report it only after alarms have flushed.
    let result = match sealed {
        Ok(Ok(wal)) => wal.close().await.map_err(|e| anyhow!("{e}")),
        Ok(Err(e)) => Err(e),
        Err(e) => Err(e),
    };
    // The log is closed: Kokonoe drains to its head, goes offline, and stops,
    // each face bounded; a hung broker cannot hold the exit.
    finish_reload.cancel();
    let reload_result = match reload {
        Some(task) => task
            .await
            .map_err(|e| anyhow!("runtime supervision task failed: {e}"))?,
        None => Ok(()),
    };
    let _ = finish_alarms.send(());
    let _ = alarm_task.await;
    stats.report("run stopped");
    // A lost or incomplete final checkpoint is an error: exit non-zero so the
    // operator knows the acknowledged head may be behind the durable data.
    result.context("the log could not be closed cleanly")?;
    reload_result.context("runtime configuration supervision failed")?;

    // Everything received is now sealed. A terminal device failure is reported
    // last, as a non-zero exit, so stored data is never lost to it.
    let device_failures = device_failures.context("source supervision failed")?;
    if !device_failures.is_empty() {
        return Err(anyhow!(
            "a device stopped with a terminal failure; fix the configuration and restart:\n{}",
            device_failures.join("\n")
        ));
    }

    let totals = totals(&counters, &alarm_counts);
    writeln!(out, "{}", style::ok(Stream::Out, stopped_line(&totals)))?;
    operations.finish();
    Ok(totals)
}

/// Native composition; the worker supervisor receives only protocol-neutral launches.
pub(crate) struct ReadServices {
    pub browse: Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>,
    pub source: Arc<dyn kyubi_adapter_contract::adapter_capabilities::SourceFactory>,
    pub history: Arc<dyn kyubi_adapter_contract::adapter_capabilities::HistoryFactory>,
}
#[derive(Clone)]
pub(crate) struct SourceFactory {
    pub(crate) browse: Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>,
    history: Arc<dyn kyubi_adapter_contract::adapter_capabilities::HistoryFactory>,
    packages: Arc<dyn kyubi_adapter_contract::adapter_capabilities::SourceFactory>,
    edge: EdgeId,
    reader: kyubi_wal::WalReader,
    recent: Arc<Recent>,
    raw: mpsc::WeakSender<Record>,
    source_batches: mpsc::WeakSender<crate::run_reload::AuditRequest>,
    backfill: mpsc::WeakSender<BackfillOutput>,
    sink: Arc<dyn AlarmSink>,
    stats: Arc<RunStats>,
    dedupe_skew: Duration,
    planning: kyubi_adapter_contract::configuration::PlanningPolicy,
    clock: crate::engine_ports::Clock,
}
impl SourceFactory {
    pub(crate) fn build_packages(
        &self,
        definitions: Vec<kyubi_adapter_contract::adapter_capabilities::SourceDefinition>,
        selected: kyubi_core::Hash32,
    ) -> anyhow::Result<Vec<crate::run_sources::Worker>> {
        let mut workers = Vec::new();
        for definition in definitions {
            if !definition.connection.enabled || definition.connection.channels.is_empty() {
                continue;
            }
            let id = kyubi_core::DeviceId::new(&definition.connection.id)?;
            let channels = definition
                .connection
                .channels
                .iter()
                .map(|w| w.source_channel(&id))
                .collect::<Result<Vec<_>, _>>()?;
            let origin = kyubi_integration::sources::origin(
                &definition.connection,
                definition.runtime_profile.as_ref(),
            )
            .map_err(anyhow::Error::msg)?;
            let state = Arc::new(
                DeviceState::with_channels(
                    id.clone(),
                    channels.iter().map(SourceChannel::id),
                    self.clock.clone(),
                )
                .with_readiness(definition.connection.policy.readiness),
            );
            let by = kyubi_core::ActorId::new("run")?;
            let context = self.clone();
            let observed = state.clone();
            workers.push(crate::run_sources::Worker {id,origin,selected,state,launch:Box::new(move |stop,run,floor|Box::pin(async move {
                let Some(live)=context.raw.upgrade() else {return FeedOutcome::Done;};
                let wanted=channels.iter().map(SourceChannel::id).collect();
                let earlier=tokio::select! {biased;()=stop.cancelled()=>return FeedOutcome::Done,
                    result=last_times_since(&context.reader,&wanted,floor,context.stats.counters.collector)=>result};
                let earlier=match earlier {Ok(earlier)=>earlier,Err(_)=>{observed.fail();return FeedOutcome::Terminal("Installed source resume boundary could not be verified".into());}};
                // Package hashes, runtime pins and credential capture can read
                // files. Keep that preparation off live Tokio worker threads;
                // creating a Source does not start a process or device intake.
                let packages=context.packages.clone();
                let position=match kyubi_core::source_position::last_sealed(&context.reader,&observed.id,origin).await {
                    Ok(position)=>position,Err(_)=>{observed.fail();return FeedOutcome::Terminal("Source replay position could not be verified".into());}
                };
                if let Some(position)=&position {observed.sealed_through.store(position.at.get(),Ordering::Release);}
                let source_context=kyubi_adapter_contract::adapter_capabilities::SourceContext {
                    position,
                    lifecycle:Some(kyubi_core::source_lifecycle::SourceLifecycle {
                        by, device:observed.id.clone(),origin,selected,
                        history:floor.map(|seq|kyubi_core::source_lifecycle::SourceHistory::Since(kyubi_core::RecordRef {log:LogId::raw(context.edge.clone()),seq})).unwrap_or(kyubi_core::source_lifecycle::SourceHistory::Legacy),
                        at:context.clock.now(),transition:kyubi_core::source_lifecycle::SourceTransition::Opened,
                    }),
                    run,last_seen:earlier.into_iter().collect(),observer:observed.clone(),
                    log:LogId::raw(context.edge.clone()),alarms:context.sink.clone(),
                };
                let history_definition=definition.clone();
                let prepared=tokio::task::spawn_blocking(move || packages.source(&definition,source_context));
                let prepared=tokio::select! {biased;()=stop.cancelled()=>return FeedOutcome::Done,result=prepared=>match result {
                    Ok(result)=>result,
                    Err(_)=>{observed.fail();return FeedOutcome::Terminal("Installed source preparation task failed".into());},
                }};
                let source=match prepared {Ok(source)=>source,Err(_)=>{observed.fail();return FeedOutcome::Terminal("Installed source preparation failed; inspect reviewed runtime/package/settings".into());}};
                let Some(out)=context.backfill.upgrade() else {return FeedOutcome::Done;};
                let policy=&history_definition.connection.policy.recovery;
                let backfill=tokio::spawn(run_backfill::run(DeviceBackfill {
                    clock:context.clock.clone(),since:floor,history:context.history.clone(),definition:history_definition.clone(),state:observed.clone(),
                    device:observed.id.clone(),channels:wanted,reader:context.reader.clone(),
                    log:LogId::raw(context.edge.clone()),run,recent:context.recent.clone(),live:live.downgrade(),out,
                    settings:crate::run_recovery::BackfillSettings {
                        plan:kyubi_history::config_of(&context.planning),dedupe_skew:context.dedupe_skew,
                        max_requests_per_s:policy.max_requests_per_s,retry_after:Duration::from_millis(policy.retry_after_ms.get()),
                        pause_poll:Duration::from_millis(policy.pause_poll_ms.get()),emitted_key_capacity:policy.emitted_key_capacity,
                    },plan_capacity:context.planning.max_chunks,retry_limit:policy.retry_limit,
                },stop.clone()));
                let Some(batches)=context.source_batches.upgrade() else{return FeedOutcome::Done;};
                let outcome=feed(source,observed,live,batches,stop.clone(),FeedTo{log:LogId::raw(context.edge),alarms:context.sink,clock:context.clock.clone()}).await;
                stop.cancel();
                let _=backfill.await;
                outcome
            }))});
        }
        Ok(workers)
    }
}

/// Where a feed seals and reports: its log, the alarm sink and the engine's clock.
struct FeedTo {
    log: LogId,
    alarms: Arc<dyn AlarmSink>,
    clock: crate::engine_ports::Clock,
}

async fn feed<S: Source + 'static>(
    mut source: S,
    state: Arc<DeviceState>,
    to_log: mpsc::Sender<Record>,
    batches: mpsc::Sender<crate::run_reload::AuditRequest>,
    stop: CancellationToken,
    to: FeedTo,
) -> FeedOutcome {
    let FeedTo { log, alarms, clock } = to;
    let connected = tokio::select! {
        biased;
        () = stop.cancelled() => return FeedOutcome::Done,
        result = source.connect() => result,
    };
    let initial_terminal = match connected {
        Err(error) if error.is_terminal() => {
            state.fail();
            Some(error)
        }
        Err(error) => {
            tracing::error!(device=%state.id,"{:#}",anyhow::Error::new(error));
            None
        }
        Ok(()) => None,
    };
    // Drain the source's first-loss evidence even when its first open failed terminally.
    // A ready shutdown forbids another connection attempt.
    let shutdown: kyubi_core::BoxFuture<'static, ()> = if initial_terminal.is_some() {
        Box::pin(std::future::ready(()))
    } else {
        Box::pin(stop.cancelled_owned())
    };
    let receipt = source.seal_observer();
    let mut events = source.run(shutdown);
    while let Some(item) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
        match item {
            Ok(mut event) => {
                if let SourceEvent::Batch { position, .. } = &event {
                    let position = position.clone();
                    let Some(receipt) = &receipt else {
                        state.fail();
                        return FeedOutcome::Terminal("Source batch has no receipt port".into());
                    };
                    if let SourceEvent::Batch { events, .. } = &event {
                        for item in events {
                            if let SourceEvent::Reading(reading) = item {
                                state.received.fetch_add(1, Ordering::Relaxed);
                                state.payload_bytes.fetch_add(
                                    reading.payload.as_bytes().len() as u64,
                                    Ordering::Relaxed,
                                );
                                state
                                    .last_received
                                    .store(reading.t_wall.get(), Ordering::Release);
                                state.note(1, Some(reading.channel.id()));
                            }
                        }
                    }
                    if let Err(error) =
                        crate::run_reload::seal_source_batch(&batches, event.into_records()).await
                    {
                        state.fail();
                        return FeedOutcome::Terminal(format!(
                            "Source batch was not sealed: {error}"
                        ));
                    }

                    state
                        .sealed_through
                        .store(position.at.get(), Ordering::Release);
                    if let Err(error) = receipt.sealed(position) {
                        return terminal(&state, &log, alarms.as_ref(), error, clock.now());
                    }
                    continue;
                }
                if matches!(&event, SourceEvent::Lifecycle(e) if matches!(e.transition, kyubi_core::source_lifecycle::SourceTransition::ReadFailed {..}))
                {
                    if let Err(error) =
                        crate::run_reload::seal_source_batch(&batches, event.into_records()).await
                    {
                        return terminal(
                            &state,
                            &log,
                            alarms.as_ref(),
                            kyubi_core::SourceError::Configuration(
                                format!("Source failure record was not sealed: {error}").into(),
                            ),
                            clock.now(),
                        );
                    }
                    continue;
                }
                if let SourceEvent::Reading(reading) = &event {
                    state.received.fetch_add(1, Ordering::Relaxed);
                    state
                        .payload_bytes
                        .fetch_add(reading.payload.as_bytes().len() as u64, Ordering::Relaxed);
                    state
                        .last_received
                        .store(clock.now().get(), Ordering::Release);
                }
                if let SourceEvent::Gap(gap) = &mut event
                    && gap.cause == GapCause::Downtime
                    && state.reconfiguring.load(Ordering::Acquire)
                {
                    gap.cause = GapCause::Reconfiguration;
                }
                let hint = match &event {
                    SourceEvent::Reading(_) => 1,
                    SourceEvent::Gap(g) if g.cause == GapCause::Disconnected => 2,
                    _ => 0,
                };
                let channel = if state.needs_readiness() {
                    match &event {
                        SourceEvent::Reading(r) => Some(r.channel.id()),
                        _ => None,
                    }
                } else {
                    None
                };
                let Ok(record) = Record::try_from(event) else {
                    state.fail();
                    return FeedOutcome::Terminal("Source batch lost its atomic boundary".into());
                };
                if to_log.send(record).await.is_err() {
                    break;
                }
                state.note(hint, channel);
            }
            Err(e) if e.is_terminal() => {
                return terminal(&state, &log, alarms.as_ref(), e, clock.now());
            }
            Err(e) => tracing::error!(device = %state.id, "{:#}", anyhow::Error::new(e)),
        }
    }
    match initial_terminal {
        Some(error) => terminal(&state, &log, alarms.as_ref(), error, clock.now()),
        None => FeedOutcome::Done,
    }
}

/// Handles a terminal device failure at once: marks the device failed for the
/// status line, raises a critical alarm, logs it, and returns it naming the
/// device. The exit status still waits for shutdown (ADR 0016).
fn terminal(
    state: &DeviceState,
    log: &LogId,
    alarms: &dyn AlarmSink,
    error: kyubi_core::SourceError,
    now: TimestampMs,
) -> FeedOutcome {
    let message = format!("device {}: {:#}", state.id, anyhow::Error::new(error));
    state.fail();
    alarms.raise(Alarm {
        kind: AlarmKind::DeviceFailed {
            reason: message.clone(),
        },
        location: AlarmSite::Device {
            log: log.clone(),
            device: state.id.clone(),
        },
        raised_at: now,
    });
    tracing::error!("{message}");
    FeedOutcome::Terminal(message)
}

/// Batches what arrives and seals each batch, until the channel closes. Returns the writer.
///
/// A failed append leaves nothing stored (ADR 0003), so the batch is tried again; the sources wait
/// meanwhile. A writer that has stopped for good, or a shutdown that cannot store the last
/// batches, is an error, and stops everything.
struct SealInputs {
    from_sources: mpsc::Receiver<Record>,
    from_backfill: mpsc::Receiver<BackfillOutput>,
    runtime_requests: mpsc::Receiver<crate::run_reload::AuditRequest>,
    business_requests: mpsc::Receiver<crate::run_business::Request>,
    business_index: kyubi_business::business::DurableIndex,
    clock: crate::engine_ports::Clock,
}
async fn seal(
    mut wal: WalWriter<Sealing>,
    policy: BatchPolicy,
    inputs: SealInputs,
    recent: Arc<Recent>,
    counters: Arc<Counters>,
    stop: CancellationToken,
) -> anyhow::Result<WalWriter<Sealing>> {
    let SealInputs {
        mut from_sources,
        mut from_backfill,
        mut runtime_requests,
        mut business_requests,
        mut business_index,
        clock,
    } = inputs;
    let mut business_open = true;
    let mut runtime_open = true;
    let mut batcher = Batcher::new(policy);
    let runtime_policy = *counters.runtime_policy();
    let mut tick =
        tokio::time::interval(Duration::from_millis(runtime_policy.ack_interval_ms.get()));
    let mut backfill_open = true;
    let mut recovered: Vec<BackfillOutput> = Vec::new();
    loop {
        // Live records first (`biased`): recovered values are sealed only when the live queue has
        // nothing ready, and in order of arrival, so a link follows its values.
        let batch = tokio::select! {
            biased;
            request = runtime_requests.recv(), if runtime_open => {
                if let Some(request)=request {
                    let pending=batcher.take();
                    if !pending.is_empty() && let Err(e)=append(&mut wal,pending,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                    // A stopped worker has completed every send before its control request.
                    // Drain the bounded queues as observed now before sealing the boundary.
                    let live=from_sources.len();
                    for _ in 0..live {
                        let Ok(record)=from_sources.try_recv() else{break};
                        if let Some(batch)=push_boundary(&mut batcher,record,clock.now())? && let Err(e)=append(&mut wal,batch,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                    }
                    let history=from_backfill.len();
                    for _ in 0..history {
                        let Ok(output)=from_backfill.try_recv() else{break};
                        if let Some(batch)=push_boundary(&mut batcher,into_record(output)?,clock.now())? && let Err(e)=append(&mut wal,batch,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                    }
                    let pending=batcher.take();
                    if !pending.is_empty() && let Err(e)=append(&mut wal,pending,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                    if let Err(e)=crate::run_reload::validate_batch(&request.events) {stop.cancel();return Err(e);}
                    if request.events.len()>policy.max_records || request.events.iter().map(kyubi_wal::batcher::framed_len).try_fold(0usize,|sum,n|sum.checked_add(n)).is_none_or(|n|n>policy.max_bytes) {stop.cancel();return Err(anyhow!("Atomic source batch exceeds configured WAL batch budget; no position acknowledged"));}
                    if let Err(e)=append(&mut wal,request.events,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                    let head=wal.head().ok_or_else(||anyhow!("runtime audit append has no head"))?;
                    let _=request.sealed.send(kyubi_core::RecordRef{log:wal.log().clone(),seq:head.id()});
                } else {runtime_open=false;}
                continue;
            },
            batch = batcher.next_batch(&mut from_sources) => match batch {
                None => break,
                Some(Ok(batch)) => batch,
                Some(Err(too_big)) => match loss_gap(&too_big.record, clock.now()) {
                    // The record is too large to ever store, but it must not
                    // vanish: seal a loss gap keeping its channel and time, so
                    // the absence is explicit (store first, silence is
                    // explicit), then go on.
                    Some(gap) => {
                        tracing::error!(
                            "{too_big}; sealing an Overflow gap for its channel instead of dropping it"
                        );
                        match batcher.push(Record::DataGap(gap.clone()), tokio::time::Instant::now())
                        {
                            Ok(Some(batch)) => batch,
                            Ok(None) => continue,
                            // A gap is tiny; this only happens with an absurdly
                            // small byte limit. Seal it alone rather than lose it.
                            Err(_) => vec![Record::DataGap(gap)],
                        }
                    }
                    None => {
                        tracing::error!("{too_big}: a record with no channel could not be stored");
                        continue;
                    }
                },
            },
            _ = tick.tick() => {
                wal.tick().await;
                continue;
            }
            request=business_requests.recv(),if business_open=>{
                if let Some(request)=request {
                    if let Err(e)=crate::run_business::seal(&mut wal,&mut business_index,request,&recent,&counters,&stop).await {stop.cancel();return Err(e);}
                } else {business_open=false;}
                continue;
            },
            n = from_backfill.recv_many(&mut recovered, runtime_policy.backfill_batch.get()), if backfill_open => {
                if n == 0 {
                    backfill_open = false;
                    continue;
                }
                match recovered.drain(..).map(into_record).collect() {
                    Ok(batch) => batch,
                    Err(e) => {
                        stop.cancel();
                        return Err(e);
                    }
                }
            }
        };
        if let Err(e) = append(&mut wal, batch, &recent, &counters, &stop).await {
            stop.cancel();
            return Err(e);
        }
    }
    // Live is done: what the backfill already handed over is sealed too, in order. A job cut off
    // here has no link yet, so its gap is still pending and the next run does it again (dedupe).
    while from_backfill.try_recv().map(|o| recovered.push(o)).is_ok() {}
    if !recovered.is_empty() {
        let batch = recovered
            .drain(..)
            .map(into_record)
            .collect::<anyhow::Result<_>>()?;
        append(&mut wal, batch, &recent, &counters, &stop).await?;
    }
    business_requests.close();
    while let Some(request) = business_requests.recv().await {
        crate::run_business::seal(
            &mut wal,
            &mut business_index,
            request,
            &recent,
            &counters,
            &stop,
        )
        .await?;
    }
    Ok(wal)
}

fn push_boundary(
    batcher: &mut Batcher,
    record: Record,
    now: TimestampMs,
) -> anyhow::Result<Option<Vec<Record>>> {
    match batcher.push(record, tokio::time::Instant::now()) {
        Ok(batch) => Ok(batch),
        Err(too_big) => {
            let gap = loss_gap(&too_big.record, now)
                .ok_or_else(|| anyhow!("oversized metadata at runtime boundary"))?;
            tracing::error!("{too_big}; sealing an overflow gap at runtime boundary");
            Ok(batcher
                .push(Record::DataGap(gap.clone()), tokio::time::Instant::now())
                .unwrap_or_else(|_| Some(vec![Record::DataGap(gap)])))
        }
    }
}

/// A backfill output as the record to seal.
fn into_record(output: BackfillOutput) -> anyhow::Result<Record> {
    Ok(match output {
        BackfillOutput::Value(reading) => Record::RawPayload(*reading),
        BackfillOutput::Link(link) => Record::of(&link)?,
    })
}

/// Seals `batch`, trying again if the append fails and the log can still be written.
pub(crate) async fn append(
    wal: &mut WalWriter<Sealing>,
    batch: Vec<Record>,
    recent: &Recent,
    counters: &Counters,
    stop: &CancellationToken,
) -> anyhow::Result<()> {
    let policy = counters.runtime_policy();
    let mut failures = 0;
    loop {
        let began = std::time::Instant::now();
        match wal.append(batch.clone()).await {
            Ok(_) => {
                let elapsed = began.elapsed();
                let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
                counters.last_append_us.store(micros, Ordering::Relaxed);
                counters
                    .worst_append_us
                    .fetch_max(micros, Ordering::Relaxed);
                counters.payload_bytes.fetch_add(
                    batch
                        .iter()
                        .filter_map(|r| {
                            if let Record::RawPayload(r) = r {
                                Some(r.payload.as_bytes().len() as u64)
                            } else {
                                None
                            }
                        })
                        .sum::<u64>(),
                    Ordering::Relaxed,
                );
                counters.append_count.fetch_add(1, Ordering::Release);
                let took = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
                counters.worst_append_ms.fetch_max(took, Ordering::Relaxed);
                if took > counters.collector.slow_append_ms.get() {
                    tracing::warn!(took_ms = took, "slow append");
                }
                batch.iter().for_each(|r| recent.note(r));
                let values = batch
                    .iter()
                    .filter(|r| matches!(r, Record::RawPayload(_)))
                    .count();
                let gaps = batch
                    .iter()
                    .filter(|r| matches!(r, Record::DataGap(_)))
                    .count();
                counters.values.fetch_add(values as u64, Ordering::Relaxed);
                counters.gaps.fetch_add(gaps as u64, Ordering::Relaxed);
                return Ok(());
            }
            Err(e) => {
                counters.append_failures.fetch_add(1, Ordering::Relaxed);
                failures += 1;
                let error = anyhow::Error::new(e);
                if wal.is_poisoned() {
                    return Err(error.context("the log can no longer be written; stopping"));
                }
                if stop.is_cancelled() && failures >= policy.shutdown_attempts.get() {
                    return Err(error.context(format!(
                        "{} records received before shutdown could not be stored",
                        batch.len()
                    )));
                }
                tracing::error!(
                    "cannot store {} records: {error:#}; trying again",
                    batch.len()
                );
                tokio::time::sleep(Duration::from_millis(policy.append_retry_ms.get())).await;
            }
        }
    }
}

/// The loss gap to seal in place of a record too large to store: it keeps the
/// record's channel and time, so a value that existed but could not be stored
/// becomes an explicit `Overflow` gap rather than silence. `None` for a record
/// that names no single channel, which a source never produces.
fn loss_gap(record: &Record, detected_at: TimestampMs) -> Option<DataGap> {
    let (channel, last_seen) = match record {
        Record::RawPayload(reading) => (reading.channel.id(), reading.t_wall),
        Record::DataGap(gap) => (gap.channel, gap.last_seen),
        _ => return None,
    };
    Some(DataGap {
        channel,
        cause: GapCause::Overflow,
        last_seen,
        detected_at,
    })
}

/// The time of the last record of each wanted channel in the log: its last reading, or the end of
/// its last gap if that is later (so a restart's `Downtime` gap begins where the last run's
/// closing gap ended). Looks at the newest records first, in growing windows, and stops once every
/// channel is found.
#[cfg(test)]
async fn last_times(
    wal: &(impl kyubi_core::LogReplay + Sync),
    wanted: &HashSet<ChannelId>,
) -> anyhow::Result<HashMap<ChannelId, TimestampMs>> {
    last_times_since(wal, wanted, None, crate::settings::bootstrap().collector).await
}
async fn last_times_since(
    wal: &impl kyubi_core::LogReplay,
    wanted: &HashSet<ChannelId>,
    floor: Option<SeqId>,
    policy: kyubi_adapter_contract::configuration::CollectorPolicy,
) -> anyhow::Result<HashMap<ChannelId, TimestampMs>> {
    let mut found = HashMap::new();
    let Some(head) = wal.head() else {
        return Ok(found);
    };
    let mut end = head.id().get();
    let mut size = policy.lookup_window_records.get() as u64;
    while end >= 1 && found.len() < wanted.len() {
        let start = end
            .saturating_sub(size - 1)
            .max(floor.map_or(1, SeqId::get));
        let from = SeqId::new(start).map_err(|e| anyhow!("{e}"))?;
        let mut window: HashMap<ChannelId, TimestampMs> = HashMap::new();
        let mut replay = wal.replay(from);
        let mut scanned = 0usize;
        while let Some(envelope) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            let envelope =
                envelope.context("cannot read the log to find where each channel stopped")?;
            scanned += 1;
            if scanned.is_multiple_of(policy.lookup_yield_records.get()) {
                tokio::task::yield_now().await;
            }
            if envelope.id().get() > end {
                break;
            }
            let (channel, time) = match envelope.record() {
                Record::RawPayload(reading) => (reading.channel.id(), reading.t_wall),
                Record::DataGap(gap) => (gap.channel, gap.detected_at),
                _ => continue,
            };
            if wanted.contains(&channel) {
                window.insert(channel, time);
            }
        }
        for (channel, time) in window {
            found.entry(channel).or_insert(time);
        }
        if floor.is_some_and(|floor| start <= floor.get()) {
            break;
        }
        end = start - 1;
        size = size.saturating_mul(2);
    }
    Ok(found)
}

/// The startup summary, one line each.
fn summary(
    setup: &Setup,
    configured: &[SourceChannel],
    filesystem: &str,
    records: Option<u64>,
    resumed: usize,
) -> Vec<String> {
    let (mapped, unmapped) = setup.names.mapped_counts(configured);
    let devices: Vec<String> = setup
        .installed
        .iter()
        .filter(|s| s.connection.enabled && !s.connection.channels.is_empty())
        .map(|s| {
            format!(
                "{} ({} channels)",
                s.connection.id,
                s.connection.channels.len()
            )
        })
        .collect();
    let log = match records {
        Some(n) => format!("{n} records, {resumed} channels resume after a downtime gap"),
        None => "new".to_owned(),
    };
    let mut lines = vec![
        format!("Edge:     {}", setup.edge),
        format!(
            "Log:      {} on {filesystem} ({log})",
            setup.log_dir.display()
        ),
        format!("Devices:  {}", devices.join(", ")),
        format!(
            "Channels: {} ({mapped} mapped, {unmapped} unmapped)",
            configured.len()
        ),
    ];
    lines.push("Running; stop with Ctrl+C or SIGTERM.".to_owned());
    lines
}

fn totals(counters: &Counters, alarms: &AlarmCounts) -> Totals {
    Totals {
        values: counters.values.load(Ordering::Relaxed),
        gaps: counters.gaps.load(Ordering::Relaxed),
        alarms: alarms.raised(),
    }
}

fn stopped_line(totals: &Totals) -> String {
    format!(
        "Stopped: {} values and {} gaps sealed, {} alarms raised.",
        totals.values, totals.gaps, totals.alarms
    )
}

/// One status line: counts and each device's link.
fn status_line(
    now: TimestampMs,
    totals: &Totals,
    dropped_alarms: u64,
    devices: &[(String, &'static str)],
) -> String {
    let links: Vec<String> = devices
        .iter()
        .map(|(id, word)| {
            let tone = match *word {
                "connected" => Tone::Ok,
                "failed" => Tone::Bad,
                _ => Tone::Warn,
            };
            format!(
                "{} {}",
                style::paint(Stream::Out, Tone::Bold, id),
                style::paint(Stream::Out, tone, word)
            )
        })
        .collect();
    let dropped = if dropped_alarms > 0 {
        style::paint(
            Stream::Out,
            Tone::Bad,
            format!(" ({dropped_alarms} dropped)"),
        )
    } else {
        String::new()
    };
    format!(
        "{} status: {} values sealed, {} gaps, {} alarms{dropped}; {}",
        time_text(now),
        totals.values,
        totals.gaps,
        totals.alarms,
        links.join(", ")
    )
}

/// Prints a status line every `every` until `stop`.
async fn status_lines(
    every: Duration,
    counters: Arc<Counters>,
    alarms: AlarmCounts,
    devices: crate::run_sources::States,
    stats: Arc<RunStats>,
    stop: CancellationToken,
    clock: crate::engine_ports::Clock,
) {
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = stop.cancelled() => {
                stats.report("stop requested");
                return;
            },
        }
        stats.report("periodic");
        let links: Vec<(String, &'static str)> = devices
            .read()
            .map(|devices| {
                devices
                    .iter()
                    .map(|d| (d.id.to_string(), d.word()))
                    .collect()
            })
            .unwrap_or_default();
        println!(
            "{}",
            status_line(
                clock.now(),
                &totals(&counters, &alarms),
                alarms.dropped(),
                &links
            )
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_statistics_survive_error_scope_exit() {
        use std::io::Write;
        use std::sync::Mutex;
        #[derive(Clone)]
        struct Capture(Arc<Mutex<Vec<u8>>>);
        impl Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let capture = Capture(bytes.clone());
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || capture.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let stats = RunStats {
                counters: Arc::default(),
            };
            stats.counters.worst_append_ms.store(42, Ordering::Relaxed);
            stats.report("before source close");
            stats.report("periodic");
            // The guard runs on Result errors as well as a clean stop.
            let failure = || -> anyhow::Result<()> {
                let _guard = stats;
                Err(anyhow!("test failure"))
            };
            assert!(failure().is_err());
        });
        let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
        assert!(text.contains("before source close"));
        assert!(text.contains("periodic"));
        assert!(text.contains("run statistics scope ended"));
        for line in text.lines() {
            assert!(line.contains("worst_append_ms=42"), "{line}");
        }
    }

    #[test]
    fn the_status_line_has_the_counts_and_every_device() {
        let totals = Totals {
            values: 120,
            gaps: 3,
            alarms: 1,
        };
        let line = status_line(
            TimestampMs::new(0),
            &totals,
            0,
            &[("a".into(), "connected"), ("b".into(), "down")],
        );
        assert_eq!(
            line,
            "1970-01-01 00:00:00.000 status: 120 values sealed, 3 gaps, 1 alarms; a connected, b down"
        );
        let dropped = status_line(TimestampMs::new(0), &totals, 4, &[]);
        assert!(dropped.contains("1 alarms (4 dropped)"), "{dropped}");
    }

    #[test]
    fn a_device_is_down_after_a_disconnected_gap_and_connected_after_a_reading() {
        use kyubi_core::{ChannelAddress, DataGap, PayloadEncoding};
        let plc = DeviceId::new("plc").unwrap();
        let channel = SourceChannel {
            device: plc.clone(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("nsu=urn:x;s=A").unwrap(),
            encoding: PayloadEncoding::U32Be,
        }
        .id();
        let state = DeviceState::new(plc, crate::engine_ports::system_clock());
        assert_eq!(state.word(), "connecting");
        let gap = |cause| {
            SourceEvent::Gap(DataGap {
                channel,
                cause,
                last_seen: TimestampMs::new(1),
                detected_at: TimestampMs::new(2),
            })
        };
        state.observe(&gap(GapCause::Downtime));
        assert_eq!(state.word(), "connecting", "a startup gap says nothing");
        state.observe(&gap(GapCause::Disconnected));
        assert_eq!(state.word(), "down");
    }

    #[tokio::test]
    async fn an_oversized_record_becomes_a_loss_gap_between_its_neighbours() {
        use kyubi_core::{Alarm, ChannelAddress, MonoNs, Payload, PayloadEncoding, RawReading};
        use kyubi_wal::{LogMode, WalConfig};

        #[derive(Debug)]
        struct NoAlarms;
        impl AlarmSink for NoAlarms {
            fn raise(&self, _: Alarm) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("e").unwrap());
        let sink: Arc<dyn AlarmSink> = Arc::new(NoAlarms);
        let config = WalConfig::builder(dir.path(), log, LogMode::Sealing, sink)
            .max_batch_bytes(512)
            .build()
            .unwrap();
        let policy = BatchPolicy::from(&config);
        let wal = WalWriter::<Sealing>::open(config).await.unwrap();

        let channel = SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("nsu=urn:x;s=A").unwrap(),
            encoding: PayloadEncoding::U32Be,
        };
        let reading = |bytes: usize, t: i64| {
            Record::RawPayload(RawReading {
                channel: channel.clone(),
                payload: Payload::from(vec![0u8; bytes]),
                run: RunId::new(1),
                t_wall: TimestampMs::new(t),
                t_mono: MonoNs::new(u64::try_from(t).unwrap()),
                t_origin: None,
                source_id: None,
                source_quality: None,
                late: None,
            })
        };

        let (tx, rx) = mpsc::channel(8);
        tx.send(reading(4, 10)).await.unwrap(); // fits
        tx.send(reading(4_096, 11)).await.unwrap(); // too big for any batch
        tx.send(reading(4, 12)).await.unwrap(); // fits
        drop(tx);

        let counters = Arc::new(Counters::default());
        let (_, no_backfill) = mpsc::channel(1);
        let wal = seal(
            wal,
            policy,
            SealInputs {
                from_sources: rx,
                from_backfill: no_backfill,
                runtime_requests: mpsc::channel(1).1,
                business_requests: mpsc::channel(1).1,
                business_index: kyubi_business::business::DurableIndex::new(100),
                clock: crate::engine_ports::system_clock(),
            },
            Arc::new(Recent::default()),
            counters.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();

        // Nothing vanished: value, then a loss gap for its channel, then value.
        let mut records = Vec::new();
        let mut replay = wal.replay(SeqId::new(1).unwrap());
        while let Some(envelope) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            records.push(envelope.unwrap().record().clone());
        }
        assert_eq!(records.len(), 3, "{records:?}");
        assert!(matches!(records[0], Record::RawPayload(_)));
        match &records[1] {
            Record::DataGap(gap) => {
                assert_eq!(gap.cause, GapCause::Overflow);
                assert_eq!(gap.channel, channel.id());
                assert_eq!(gap.last_seen, TimestampMs::new(11));
            }
            other => panic!("expected a loss gap, got {other:?}"),
        }
        assert!(matches!(records[2], Record::RawPayload(_)));
        assert_eq!(counters.values.load(Ordering::Relaxed), 2);
        assert_eq!(counters.gaps.load(Ordering::Relaxed), 1);
    }

    /// ADR 0007 "As built" after backfill (ADR 0015): a recovered value is sealed after later live
    /// readings with a source time inside its gap. The restart's last-seen scan takes the newest
    /// record in log order and its `t_wall`; a backfilled reading's `t_wall` is its arrival, so
    /// log order and `t_wall` still agree and the source time (`t_origin`) never moves the
    /// `Downtime` gap's start back into the recovered gap.
    #[tokio::test]
    async fn backfilled_readings_sealed_late_do_not_move_the_downtime_gap_start_back() {
        use kyubi_core::{
            ChannelAddress, LateDelivery, MonoNs, Payload, PayloadEncoding, RawReading, RecordRef,
        };
        use kyubi_history_contract::{GapRecovery, RecoveredValues, RecoveryOutcome};

        let dir = tempfile::tempdir().unwrap();
        let log = raw_log();
        let config = WalConfig::builder(dir.path(), log.clone(), LogMode::Sealing, quiet())
            .build()
            .unwrap();
        let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();

        let channel = |tag: &str| SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(format!("nsu=urn:x;s={tag}")).unwrap(),
            encoding: PayloadEncoding::U32Be,
        };
        let (a, b) = (channel("A"), channel("B"));
        let reading = |c: &SourceChannel, wall: i64, origin: i64, late: Option<LateDelivery>| {
            Record::RawPayload(RawReading {
                channel: c.clone(),
                payload: Payload::from(vec![0, 0, 0, 1]),
                run: RunId::new(1),
                t_wall: TimestampMs::new(wall),
                t_mono: MonoNs::new(u64::try_from(wall).unwrap()),
                t_origin: Some(TimestampMs::new(origin)),
                source_id: None,
                source_quality: None,
                late,
            })
        };
        let gap = |c: &SourceChannel, last_seen: i64, detected_at: i64| {
            Record::DataGap(DataGap {
                channel: c.id(),
                cause: GapCause::Disconnected,
                last_seen: TimestampMs::new(last_seen),
                detected_at: TimestampMs::new(detected_at),
            })
        };
        let at = |seq: u64| RecordRef {
            log: log.clone(),
            seq: SeqId::new(seq).unwrap(),
        };
        let late = |seq: u64| Some(LateDelivery::Backfill { gap: at(seq) });

        // A run with an outage on both channels (gap records 3 and 4), then live again.
        wal.append(vec![
            reading(&a, 1_000, 1_000, None),
            reading(&b, 1_000, 1_000, None),
            gap(&a, 1_000, 3_000),
            gap(&b, 1_000, 3_000),
            reading(&a, 20_000, 20_000, None),
            reading(&b, 20_000, 20_000, None),
        ])
        .await
        .unwrap();
        // Backfill: A's recovered value lands between live readings; B's is B's newest record,
        // followed only by its link. Both carry a source time from inside the outage.
        wal.append(vec![
            reading(&a, 21_000, 2_000, late(3)),
            reading(&a, 22_000, 22_000, None),
            reading(&b, 21_500, 2_500, late(4)),
            Record::of(&GapRecovery {
                gap: at(4),
                recovered: Some(RecoveredValues {
                    count: std::num::NonZeroU64::MIN,
                    first_origin: TimestampMs::new(2_500),
                    last_origin: TimestampMs::new(2_500),
                }),
                outcome: RecoveryOutcome::Full,
                dedupe: None,
            })
            .unwrap(),
        ])
        .await
        .unwrap();

        // The crash restart's scan.
        let wanted: HashSet<ChannelId> = [a.id(), b.id()].into();
        let found = last_times(&wal, &wanted).await.unwrap();
        let small = kyubi_adapter_contract::configuration::CollectorPolicy {
            lookup_window_records: std::num::NonZeroUsize::new(1).unwrap(),
            lookup_yield_records: std::num::NonZeroUsize::new(1).unwrap(),
            ..Default::default()
        };
        assert_eq!(
            last_times_since(&wal, &wanted, None, small).await.unwrap(),
            found
        );
        // A: its last live reading, after the late one in the log.
        assert_eq!(found[&a.id()], TimestampMs::new(22_000));
        // B: the backfilled reading's arrival, never its source time inside the gap, and not
        // before B's last live reading.
        assert_eq!(found[&b.id()], TimestampMs::new(21_500));
        assert!(found[&b.id()] >= TimestampMs::new(20_000));
        wal.close().await.unwrap();
    }

    use kyubi_core::testing::{FakeEvent, FakeSource};

    fn device_state(id: &str) -> Arc<DeviceState> {
        Arc::new(DeviceState::new(
            DeviceId::new(id).unwrap(),
            crate::engine_ports::system_clock(),
        ))
    }

    fn raw_log() -> LogId {
        LogId::raw(EdgeId::new("e").unwrap())
    }

    fn quiet() -> Arc<dyn AlarmSink> {
        Arc::new(kyubi_core::testing::RecordingAlarms::new())
    }

    #[tokio::test]
    async fn a_terminal_failure_raises_a_critical_alarm_and_marks_the_device_failed() {
        let (to_log, _rx) = mpsc::channel(8);
        let source =
            FakeSource::new(vec![], vec![]).failing_connect_terminal("missing client certificate");
        let alarms = kyubi_core::testing::RecordingAlarms::new();
        let state = device_state("plc");
        // The feeder returns at once: the alarm needs no shutdown to be raised.
        let outcome = feed(
            source,
            state.clone(),
            to_log,
            mpsc::channel(1).0,
            CancellationToken::new(),
            FeedTo {
                log: raw_log(),
                alarms: Arc::new(alarms.clone()),
                clock: crate::engine_ports::system_clock(),
            },
        )
        .await;
        assert!(matches!(outcome, FeedOutcome::Terminal(_)));
        let raised = alarms.alarms();
        assert_eq!(raised.len(), 1);
        assert_eq!(raised[0].severity(), kyubi_core::Severity::Critical);
        match &raised[0].kind {
            AlarmKind::DeviceFailed { reason } => {
                assert!(reason.contains("missing client certificate"), "{reason}")
            }
            other => panic!("expected DeviceFailed, got {other:?}"),
        }
        assert!(matches!(
            &raised[0].location,
            AlarmSite::Device { device, .. } if device.as_str() == "plc"
        ));
        assert_eq!(state.word(), "failed");
        let line = status_line(
            TimestampMs::new(0),
            &Totals {
                values: 0,
                gaps: 0,
                alarms: 1,
            },
            0,
            &[("plc".into(), state.word())],
        );
        assert!(line.ends_with("plc failed"), "{line}");
    }

    #[tokio::test]
    async fn a_missing_certificate_is_a_terminal_failure() {
        let (to_log, _rx) = mpsc::channel(8);
        let source =
            FakeSource::new(vec![], vec![]).failing_connect_terminal("missing client certificate");
        let outcome = feed(
            source,
            device_state("plc"),
            to_log,
            mpsc::channel(1).0,
            CancellationToken::new(),
            FeedTo {
                log: raw_log(),
                alarms: quiet(),
                clock: crate::engine_ports::system_clock(),
            },
        )
        .await;
        match outcome {
            FeedOutcome::Terminal(message) => {
                assert!(message.contains("plc"), "{message}");
                assert!(message.contains("missing client certificate"), "{message}");
            }
            other => panic!("expected a terminal failure, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_terminal_config_error_on_the_stream_stops_the_feeder() {
        let (to_log, _rx) = mpsc::channel(8);
        let source = FakeSource::new(
            vec![],
            vec![FakeEvent::FailTerminal("bad security setup".into())],
        );
        match feed(
            source,
            device_state("plc"),
            to_log,
            mpsc::channel(1).0,
            CancellationToken::new(),
            FeedTo {
                log: raw_log(),
                alarms: quiet(),
                clock: crate::engine_ports::system_clock(),
            },
        )
        .await
        {
            FeedOutcome::Terminal(message) => {
                assert!(message.contains("bad security setup"), "{message}")
            }
            other => panic!("expected a terminal failure, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_retryable_error_then_shutdown_ends_cleanly() {
        // A dropped connection is retryable: it is logged, the source goes on,
        // and a requested shutdown then ends the stream as Done (exit 0).
        let (to_log, _rx) = mpsc::channel(8);
        let source = FakeSource::new(
            vec![],
            vec![
                FakeEvent::Fail("dropped connection".into()),
                FakeEvent::AwaitShutdown,
            ],
        );
        let stop = CancellationToken::new();
        let handle = tokio::spawn(feed(
            source,
            device_state("plc"),
            to_log,
            mpsc::channel(1).0,
            stop.clone(),
            FeedTo {
                log: raw_log(),
                alarms: quiet(),
                clock: crate::engine_ports::system_clock(),
            },
        ));
        stop.cancel();
        assert!(matches!(handle.await.unwrap(), FeedOutcome::Done));
    }

    #[tokio::test]
    async fn a_panicking_feeder_is_a_terminal_failure() {
        assert!(feeder_failure(Ok(FeedOutcome::Done)).is_none());
        assert_eq!(
            feeder_failure(Ok(FeedOutcome::Terminal("boom".into()))).as_deref(),
            Some("boom")
        );
        let handle: tokio::task::JoinHandle<FeedOutcome> =
            tokio::spawn(async { panic!("feeder panic") });
        let failure = feeder_failure(handle.await).expect("a panic is a failure");
        assert!(failure.contains("a device task failed"), "{failure}");
    }
    #[tokio::test]
    async fn terminal_open_drains_first_loss_before_failing_without_reconnecting() {
        let device = DeviceId::new("fixture").unwrap();
        let channel = kyubi_adapter_contract::adapter_source::WireChannel {
            protocol: kyubi_adapter_contract::adapter_source::WireProtocol {
                namespace: "fixture".into(),
            },
            address: "point".into(),
            encoding: "bytes".into(),
            settings: Default::default(),
        }
        .source_channel(&device)
        .unwrap();
        let gap = kyubi_core::DataGap {
            channel: channel.id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(1),
            detected_at: TimestampMs::new(2),
        };
        let state = Arc::new(DeviceState::new(
            device,
            crate::engine_ports::system_clock(),
        ));
        let (to_log, mut logged) = mpsc::channel(2);
        let outcome = feed(
            kyubi_core::testing::FakeSource::new(
                vec![channel],
                vec![
                    kyubi_core::testing::FakeEvent::AwaitShutdown,
                    kyubi_core::testing::FakeEvent::Gap(gap.clone()),
                ],
            )
            .failing_connect_terminal("fixture refusal"),
            state.clone(),
            to_log,
            mpsc::channel(1).0,
            CancellationToken::new(),
            FeedTo {
                log: LogId::raw(EdgeId::new("fixture").unwrap()),
                alarms: Arc::new(kyubi_core::testing::RecordingAlarms::default()),
                clock: crate::engine_ports::system_clock(),
            },
        )
        .await;
        assert!(matches!(outcome, FeedOutcome::Terminal(_)));
        assert_eq!(state.word(), "failed");
        assert_eq!(logged.try_recv().unwrap(), Record::DataGap(gap));
    }
    #[tokio::test]
    async fn source_failure_is_sealed_before_retry_and_crash_limit_raises_one_alarm() {
        use kyubi_core::source_lifecycle::*;
        use kyubi_core::{ActorId, Hash32, RecordRef};
        let event = SourceLifecycle {
            by: ActorId::new("test").unwrap(),
            device: DeviceId::new("fixture").unwrap(),
            origin: Hash32::from_bytes([1; 32]),
            selected: Hash32::from_bytes([2; 32]),
            history: SourceHistory::Legacy,
            at: TimestampMs::new(0),
            transition: SourceTransition::ReadFailed {
                next_try: TimestampMs::new(100),
            },
        };
        let source = FakeSource::new(
            vec![],
            vec![
                FakeEvent::Lifecycle(event),
                FakeEvent::FailTerminal(
                    "Source crash restart limit (2 per hour) reached; source stopped".into(),
                ),
            ],
        );
        let alarms = kyubi_core::testing::RecordingAlarms::new();
        let (audit, mut requests) = mpsc::channel(1);
        let task = tokio::spawn(feed(
            source,
            device_state("fixture"),
            mpsc::channel(1).0,
            audit,
            CancellationToken::new(),
            FeedTo {
                log: raw_log(),
                alarms: Arc::new(alarms.clone()),
                clock: crate::engine_ports::system_clock(),
            },
        ));
        let request = requests.recv().await.unwrap();
        assert!(
            matches!(&request.events[0],Record::SourceLifecycle(e) if matches!(e.transition,SourceTransition::ReadFailed{..}))
        );
        assert!(!task.is_finished());
        assert!(alarms.alarms().is_empty());
        request
            .sealed
            .send(RecordRef {
                log: raw_log(),
                seq: SeqId::FIRST,
            })
            .unwrap();
        assert!(matches!(task.await.unwrap(), FeedOutcome::Terminal(_)));
        assert_eq!(alarms.alarms().len(), 1);
    }
}

#[cfg(test)]
#[path = "../tests/support/source_handover.rs"]
mod source_handover;

#[cfg(test)]
mod hand_over_tests {
    use super::*;
    use std::cell::Cell;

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
        let store = crate::state::store(&config);
        let before = crate::run_reload::Snapshot::capture(
            &config,
            &store,
            &Default::default(),
            &crate::engine_ports::disk(),
        )
        .unwrap();
        assert!(
            before
                == crate::run_reload::Snapshot::capture(
                    &config,
                    &store,
                    &Default::default(),
                    &crate::engine_ports::disk()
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
                != crate::run_reload::Snapshot::capture(
                    &config,
                    &store,
                    &Default::default(),
                    &crate::engine_ports::disk()
                )
                .unwrap()
        );
    }
}
